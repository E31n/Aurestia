//! Sources: their settings, and how far they were scanned.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::error::ErrorCode;
use au_contracts::ids::SourceId;
use au_contracts::provider::{SourceConfig, SourceKind, SyncCursor};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::sources::SourceRepo;
use au_testkit::FakeRuntime;
use serde_json::json;

async fn open() -> (Db, SourceRepo) {
    let config = DbConfig {
        location: DbLocation::Memory,
        readers: 1,
    };
    let db = Db::open(config, FakeRuntime::new()).await.unwrap();
    (db.clone(), SourceRepo::new(db))
}

fn server(name: &str) -> SourceConfig {
    SourceConfig {
        id: SourceId(0),
        kind: SourceKind::HttpPlugin,
        name: name.to_owned(),
        enabled: true,
        priority: 0,
        base_url: Some("https://music.test".to_owned()),
        username: Some("somebody".to_owned()),
        options: json!({ "certificateSha256": "ab" }),
    }
}

#[tokio::test]
async fn a_source_is_kept_as_it_was_given() {
    let (_, repo) = open().await;
    let first = repo.add(server("One"), 10).await.unwrap();
    let second = repo.add(server("Two"), 20).await.unwrap();
    let all = repo.list().await.unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(
        all[0].config,
        SourceConfig {
            id: first,
            ..server("One")
        }
    );
    assert_eq!((all[0].last_sync_at, all[0].tracks), (None, 0));
    assert_eq!(repo.get(second).await.unwrap(), all[1]);
    assert_eq!(repo.get(SourceId(99)).await.unwrap_err().code, ErrorCode::NotFound);
}

#[tokio::test]
async fn a_managed_plugin_has_one_source_even_when_the_port_changes() {
    let (_, repo) = open().await;
    let mut plugin = server("Radio");
    plugin.options = json!({"plugin":"radio"});
    let id = repo.add(plugin.clone(), 1).await.unwrap();
    plugin.base_url = Some("https://music.test:1234".to_owned());
    assert_eq!(repo.add(plugin.clone(), 2).await.unwrap_err().code, ErrorCode::Conflict);
    plugin.id = id;
    repo.update(plugin).await.unwrap();
    // The same display name or host alone says nothing about the plugin's identity.
    repo.add(server("Radio"), 3).await.unwrap();
    let mut other = server("Radio");
    other.options = json!({"plugin":"another"});
    repo.add(other, 4).await.unwrap();
    assert_eq!(repo.list().await.unwrap().len(), 3);
}

#[tokio::test]
async fn old_plugin_duplicates_keep_the_populated_source_without_erasing_data() {
    let (db, repo) = open().await;
    let empty = repo.add(server("Radio"), 1).await.unwrap();
    let populated = repo.add(server("Radio"), 2).await.unwrap();
    db.write("old duplicate registrations", move |tx| {
        tx.execute("UPDATE sources SET options_json = ?1", [r#"{"plugin":"radio"}"#])?;
        tx.execute_batch("INSERT INTO tracks(id, title, sort_title, duration_ms, match_key, added_at) VALUES (1, 'song', 't', 1, 'k', 0)")?;
        tx.execute(
            "INSERT INTO track_versions(track_id, source_id, item, title, duration_ms, meta_json, codec, joined)
             VALUES (1, ?1, 'item', 'song', 1, '{}', 'mp3', 1)",
            [populated.0],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let listed = repo.list().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].config.id, populated);
    assert_eq!(repo.get(empty).await.unwrap().tracks, 0);
    assert_eq!(repo.get(populated).await.unwrap().tracks, 1);
}

#[tokio::test]
async fn another_address_scans_from_the_beginning() {
    let (_, repo) = open().await;
    let id = repo.add(server("One"), 10).await.unwrap();
    assert_eq!(repo.cursor(id).await.unwrap(), None);
    repo.scanned(id, Some(SyncCursor("c1".into())), 30).await.unwrap();
    // A scan whose likes could not be compared keeps the old place.
    repo.scanned(id, None, 40).await.unwrap();
    assert_eq!(repo.cursor(id).await.unwrap(), Some(SyncCursor("c1".into())));
    assert_eq!(repo.get(id).await.unwrap().last_sync_at, Some(40));

    let renamed = SourceConfig {
        id,
        ..server("Another name")
    };
    repo.update(renamed.clone()).await.unwrap();
    assert_eq!(repo.cursor(id).await.unwrap(), Some(SyncCursor("c1".into())));
    let moved = SourceConfig {
        base_url: Some("https://other.test".into()),
        ..renamed
    };
    repo.update(moved.clone()).await.unwrap();
    assert_eq!(repo.get(id).await.unwrap().config, moved);
    assert_eq!(repo.cursor(id).await.unwrap(), None);
    let gone = SourceConfig {
        id: SourceId(99),
        ..moved
    };
    assert_eq!(repo.update(gone).await.unwrap_err().code, ErrorCode::NotFound);
}

#[tokio::test]
async fn priority_decides_between_equal_versions() {
    let (db, repo) = open().await;
    let low = repo.add(server("Low"), 0).await.unwrap();
    let high = repo.add(server("High"), 0).await.unwrap();
    db.write("two versions of a song", move |tx| {
        let meta = r#"{"key":"k","sortTitle":"t","reading":"","artists":[],"albumArtist":null,"genres":[],"mbid":null}"#;
        tx.execute_batch("INSERT INTO tracks(id, title, sort_title, duration_ms, match_key, added_at) VALUES (1, 'low', 't', 1, 'k', 0)")?;
        for (source, title) in [(low, "low"), (high, "high")] {
            tx.execute(
                "INSERT INTO track_versions(track_id, source_id, item, title, duration_ms, meta_json, codec, joined) \
                 VALUES (1, ?1, ?2, ?2, 1, ?3, 'mp3', 1)",
                rusqlite::params![source.0, title, meta],
            )?;
        }
        Ok(())
    })
    .await
    .unwrap();
    repo.update(SourceConfig {
        id: high,
        priority: 5,
        ..server("High")
    })
    .await
    .unwrap();
    let title: String = db
        .read(|conn| conn.query_row("SELECT title FROM tracks WHERE id = 1", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(title, "high");
    assert_eq!(repo.get(high).await.unwrap().tracks, 1);
}

//! Playlists and their editable order.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::engine::{SmartRules, TrackSort, TrackSortKey};
use au_contracts::error::ErrorCode;
use au_contracts::ids::{PlaylistId, SourceId, TrackId};
use au_contracts::model::{PlaylistKind, SyncState};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::playlists::{NewPlaylist, PlaylistRepo, PlaylistSyncInfo};
use au_testkit::FakeRuntime;
use rusqlite::params;

struct Fixture {
    source: SourceId,
    tracks: Vec<TrackId>,
}

async fn open() -> Db {
    Db::open(
        DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        },
        FakeRuntime::new(),
    )
    .await
    .unwrap()
}

async fn fill(db: &Db, count: usize) -> Fixture {
    db.write::<Fixture>("seed playlist fixtures", move |tx| {
        tx.execute(
            "INSERT INTO sources(kind, name, created_at) VALUES ('local', 'Local', 0)",
            [],
        )?;
        let source = SourceId(tx.last_insert_rowid());
        let mut insert_track = tx.prepare(
            "INSERT INTO tracks(title, sort_title, duration_ms, match_key, added_at) VALUES (?1, ?1, ?2, ?3, 0)",
        )?;
        let mut tracks = Vec::with_capacity(count);
        for index in 0..count {
            let title = format!("Song {index}");
            let duration = 1_000 + u32::try_from(index).unwrap_or(0);
            let key = format!("key{index}");
            insert_track.execute(params![title, duration, key])?;
            tracks.push(TrackId(tx.last_insert_rowid()));
        }
        Ok(Fixture { source, tracks })
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn custom_playlist_pictures_are_independent_and_replaced_atomically() {
    let repo = PlaylistRepo::new(open().await);
    let left = repo.create(NewPlaylist::manual("Left"), 1).await.unwrap();
    let right = repo.create(NewPlaylist::manual("Right"), 1).await.unwrap();
    repo.set_artwork(left, false, Some(vec![1]), 2).await.unwrap();
    repo.set_artwork(right, false, Some(vec![2]), 2).await.unwrap();
    let rows = repo.artwork(vec![left, right]).await.unwrap();
    let old = rows[0].0.custom.unwrap();
    let other = rows[1].0.custom.unwrap();
    assert_ne!(old, other);

    repo.set_artwork(left, false, Some(vec![3]), 3).await.unwrap();
    let replacement = repo.artwork(vec![left]).await.unwrap()[0].0.custom.unwrap();
    assert_ne!(old, replacement);
    assert_eq!(repo.picture(old).await.unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(repo.picture(replacement).await.unwrap(), vec![3]);
    repo.set_artwork(left, true, None, 4).await.unwrap();
    let rows = repo.artwork(vec![left]).await.unwrap();
    assert!(rows[0].0.first_only && rows[0].0.custom.is_none());
    assert_eq!(repo.picture(replacement).await.unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(repo.picture(other).await.unwrap(), vec![2]);
    repo.delete(right).await.unwrap();
    assert_eq!(repo.picture(other).await.unwrap_err().code, ErrorCode::NotFound);
}

#[tokio::test]
async fn playlists_list_and_edit() {
    let db = open().await;
    let fixture = fill(&db, 4).await;
    let repo = PlaylistRepo::new(db.clone());
    let playlist = repo
        .create(
            NewPlaylist {
                source: Some(fixture.source),
                ..NewPlaylist::manual("Road")
            },
            100,
        )
        .await
        .unwrap();

    repo.insert_at(playlist, 0, fixture.tracks[0], 110).await.unwrap();
    repo.insert_at(playlist, 1, fixture.tracks[1], 120).await.unwrap();
    repo.insert_at(playlist, 0, fixture.tracks[2], 130).await.unwrap();

    let playlists = repo.list().await.unwrap();
    let road = playlists.iter().find(|item| item.id == playlist).unwrap();
    assert_eq!(road.name, "Road");
    assert_eq!(road.kind, PlaylistKind::Manual);
    assert_eq!(road.sync, SyncState::LocalOnly);
    assert_eq!(road.source, Some(fixture.source));
    assert_eq!(road.cover, None);
    assert_eq!(road.track_count, 3);
    assert_eq!(road.duration_ms, 3_003);
    assert_eq!(road.updated_at, 130);
    assert_eq!(road.rules, None);

    let page = repo.items(playlist, 0, 10).await.unwrap();
    assert_eq!(page.total, 3);
    assert_eq!(
        page.items.iter().map(|item| item.track).collect::<Vec<_>>(),
        vec![fixture.tracks[2], fixture.tracks[0], fixture.tracks[1]]
    );
    assert_eq!(page.items[0].added_at, 130);
    let middle = repo.items(playlist, 1, 1).await.unwrap();
    assert_eq!(middle.total, 3);
    assert_eq!(middle.items.len(), 1);
    assert_eq!(middle.items[0].track, fixture.tracks[0]);

    repo.rename(playlist, "Road Trip", 140).await.unwrap();
    let playlists = repo.list().await.unwrap();
    let road = playlists.iter().find(|item| item.id == playlist).unwrap();
    assert_eq!(road.name, "Road Trip");
    assert_eq!(road.updated_at, 140);

    repo.set_sync(playlist, SyncState::Synced, 150).await.unwrap();
    let playlists = repo.list().await.unwrap();
    assert_eq!(
        playlists.iter().find(|item| item.id == playlist).map(|item| item.sync),
        Some(SyncState::Synced)
    );

    let info = PlaylistSyncInfo {
        source: Some(fixture.source),
        remote_key: Some("remote-1".into()),
        remote_rev: Some("rev-1".into()),
        base_json: Some("[]".into()),
    };
    repo.set_sync_info(playlist, info.clone(), 160).await.unwrap();
    assert_eq!(repo.sync_info(playlist).await.unwrap(), info);
    assert_eq!(
        repo.find_by_remote(fixture.source, "remote-1").await.unwrap(),
        Some(playlist)
    );

    let page = repo.items(playlist, 0, 10).await.unwrap();
    let moved_rank = page.items[1].rank.clone();
    repo.move_item(playlist, &moved_rank, 0, 170).await.unwrap();
    let page = repo.items(playlist, 0, 10).await.unwrap();
    assert_eq!(
        page.items.iter().map(|item| item.track).collect::<Vec<_>>(),
        vec![fixture.tracks[0], fixture.tracks[2], fixture.tracks[1]]
    );

    let removed_rank = page.items[1].rank.clone();
    repo.remove(playlist, &[removed_rank], 180).await.unwrap();
    let page = repo.items(playlist, 0, 10).await.unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(
        page.items.iter().map(|item| item.track).collect::<Vec<_>>(),
        vec![fixture.tracks[0], fixture.tracks[1]]
    );

    repo.replace_items(playlist, &[fixture.tracks[1], fixture.tracks[0]], 190)
        .await
        .unwrap();
    let all = repo.all_items(playlist).await.unwrap();
    assert_eq!(
        all.iter().map(|item| item.track).collect::<Vec<_>>(),
        vec![fixture.tracks[1], fixture.tracks[0]]
    );
    let playlists = repo.list().await.unwrap();
    assert_eq!(
        playlists
            .iter()
            .find(|item| item.id == playlist)
            .map(|item| item.updated_at),
        Some(190)
    );

    let rules = SmartRules {
        match_all: true,
        rules: Vec::new(),
        sort: TrackSort {
            by: TrackSortKey::Title,
            descending: false,
        },
        limit: Some(25),
    };
    let smart = repo.save_smart(None, "Smart", &rules, 200).await.unwrap();
    let playlists = repo.list().await.unwrap();
    let found = playlists.iter().find(|item| item.id == smart).unwrap();
    assert_eq!(found.kind, PlaylistKind::Smart);
    assert_eq!(found.rules.as_ref(), Some(&rules));
    repo.save_smart(Some(smart), "Smart Two", &rules, 210).await.unwrap();
    let playlists = repo.list().await.unwrap();
    let found = playlists.iter().find(|item| item.id == smart).unwrap();
    assert_eq!(found.name, "Smart Two");

    repo.delete(playlist).await.unwrap();
    let playlists = repo.list().await.unwrap();
    assert!(playlists.iter().all(|item| item.id != playlist));
    assert_eq!(repo.items(playlist, 0, 10).await.unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(repo.all_items(playlist).await.unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(
        repo.rename(playlist, "Gone", 220).await.unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(
        repo.set_sync(playlist, SyncState::LocalOnly, 220)
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(repo.sync_info(playlist).await.unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(repo.delete(playlist).await.unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(
        repo.insert_at(playlist, 0, fixture.tracks[0], 220)
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(
        repo.save_smart(Some(PlaylistId(9_999)), "Ghost", &rules, 220)
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn move_rewrites_one_row() {
    let db = open().await;
    let fixture = fill(&db, 10_000).await;
    let repo = PlaylistRepo::new(db.clone());
    let playlist = repo.create(NewPlaylist::manual("Big"), 1).await.unwrap();
    repo.insert_many_at(playlist, 0, &fixture.tracks, 2).await.unwrap();

    let last = repo.items(playlist, 9_999, 1).await.unwrap();
    assert_eq!(last.total, 10_000);
    assert_eq!(last.items.len(), 1);
    assert_eq!(last.items[0].track, fixture.tracks[9_999]);
    let from = last.items[0].rank.clone();

    db.write::<()>("audit playlist items", |tx| {
        tx.execute_batch(
            "CREATE TABLE playlist_item_changes (kind TEXT NOT NULL);
             CREATE TRIGGER audit_pi_insert AFTER INSERT ON playlist_items BEGIN INSERT INTO playlist_item_changes(kind) VALUES ('insert'); END;
             CREATE TRIGGER audit_pi_update AFTER UPDATE ON playlist_items BEGIN INSERT INTO playlist_item_changes(kind) VALUES ('update'); END;
             CREATE TRIGGER audit_pi_delete AFTER DELETE ON playlist_items BEGIN INSERT INTO playlist_item_changes(kind) VALUES ('delete'); END;",
        )
    })
    .await
    .unwrap();

    repo.move_item(playlist, &from, 0, 3).await.unwrap();
    let changes: u32 = db
        .read(|conn| conn.query_row("SELECT COUNT(*) FROM playlist_item_changes", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(changes, 1, "only the moved row is rewritten");
    let page = repo.items(playlist, 0, 2).await.unwrap();
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.items[0].track, fixture.tracks[9_999]);
    assert_eq!(page.items[1].track, fixture.tracks[0]);
    assert_eq!(page.total, 10_000);
}

#[tokio::test]
async fn same_track_twice_is_fine() {
    let db = open().await;
    let fixture = fill(&db, 1).await;
    let repo = PlaylistRepo::new(db.clone());
    let playlist = repo.create(NewPlaylist::manual("Twice"), 1).await.unwrap();
    let track = fixture.tracks[0];
    repo.insert_at(playlist, 0, track, 2).await.unwrap();
    repo.insert_at(playlist, 1, track, 3).await.unwrap();

    let page = repo.items(playlist, 0, 10).await.unwrap();
    assert_eq!(page.items.len(), 2);
    assert_ne!(page.items[0].rank, page.items[1].rank);
    let removed = page.items[0].rank.clone();
    let kept = page.items[1].rank.clone();
    repo.remove(playlist, &[removed], 4).await.unwrap();
    let page = repo.items(playlist, 0, 10).await.unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].track, track);
    assert_eq!(page.items[0].rank, kept);

    repo.insert_at(playlist, 0, track, 5).await.unwrap();
    let page = repo.items(playlist, 0, 10).await.unwrap();
    assert_eq!(page.items.len(), 2);
    let moved = page.items[1].rank.clone();
    let still = page.items[0].rank.clone();
    repo.move_item(playlist, &moved, 0, 6).await.unwrap();
    let ranks = repo
        .all_items(playlist)
        .await
        .unwrap()
        .into_iter()
        .map(|item| item.rank)
        .collect::<Vec<_>>();
    assert_eq!(ranks.len(), 2);
    assert!(ranks.contains(&still), "the other equal entry stays");
    assert!(!ranks.contains(&moved), "the moved entry got a new rank");
}

#[tokio::test]
async fn rank_never_runs_out() {
    let db = open().await;
    let fixture = fill(&db, 5_000).await;
    let repo = PlaylistRepo::new(db.clone());
    let playlist = repo.create(NewPlaylist::manual("Many"), 1).await.unwrap();
    for (index, &track) in fixture.tracks.iter().enumerate() {
        repo.insert_at(playlist, 0, track, 2).await.unwrap();
        if index % 500 == 499 {
            let page = repo
                .items(playlist, 0, u32::try_from(index + 1).unwrap())
                .await
                .unwrap();
            assert_eq!(page.items.len(), index + 1);
            for (position, item) in page.items.iter().enumerate() {
                assert_eq!(item.track, fixture.tracks[index - position]);
                assert!(
                    item.rank.len() < 64,
                    "rank at {position} is {} characters: {}",
                    item.rank.len(),
                    item.rank
                );
                assert!(
                    item.rank.bytes().any(|byte| byte != b'0'),
                    "rank must not be only zeros"
                );
            }
            for pair in page.items.windows(2) {
                assert!(
                    pair[0].rank.as_bytes() < pair[1].rank.as_bytes(),
                    "{} comes before {}",
                    pair[0].rank,
                    pair[1].rank
                );
            }
        }
    }
}

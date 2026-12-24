//! The outbox: offline changes are kept, replaced cleanly and retried on schedule.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::ids::{SourceId, UnixMs, VersionId};
use au_contracts::library::{Outgoing, StateField};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::outbox::{
    DROP_AFTER_MS, FailOutcome, OutboxRepo, encode_payload, retry_at, retry_delay_ms,
};
use au_testkit::FakeRuntime;
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Change {
    Liked { on: bool },
    Text { value: String },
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

async fn seed_source(db: &Db) -> SourceId {
    db.write::<SourceId>("seed source", |tx| {
        tx.execute(
            "INSERT INTO sources(kind, name, created_at) VALUES ('subsonic', 'Server', 0)",
            [],
        )?;
        Ok(SourceId(tx.last_insert_rowid()))
    })
    .await
    .unwrap()
}

async fn outbox_count(db: &Db) -> i64 {
    db.read(|conn| conn.query_row("SELECT COUNT(*) FROM outbox", [], |row| row.get(0)))
        .await
        .unwrap()
}

async fn setting_count(db: &Db, key: &'static str) -> i64 {
    db.read(move |conn| conn.query_row("SELECT COUNT(*) FROM settings WHERE key = ?1", [key], |row| row.get(0)))
        .await
        .unwrap()
}

#[tokio::test]
async fn newer_change_replaces_older() {
    let db = open().await;
    let source = seed_source(&db).await;
    let repo = OutboxRepo::new(db.clone());

    let first = repo
        .push("likes", Some("song-1"), Some(source), &Change::Liked { on: true }, 100)
        .await
        .unwrap();
    let second = repo
        .push("likes", Some("song-1"), Some(source), &Change::Liked { on: false }, 200)
        .await
        .unwrap();
    assert_ne!(second, first, "a replacement gets a new id");
    let third = repo
        .push("likes", Some("song-1"), Some(source), &Change::Liked { on: true }, 300)
        .await
        .unwrap();
    assert_ne!(third, second);
    assert_ne!(third, first);
    assert_eq!(outbox_count(&db).await, 1, "one waiting entry for one key");

    let due = repo.due("likes", 300, 10).await.unwrap();
    assert_eq!(due.len(), 1);
    let entry = &due[0];
    assert_eq!(entry.id, third);
    assert_eq!(entry.source, Some(source));
    assert_eq!(entry.dedupe_key.as_deref(), Some("song-1"));
    assert_eq!(entry.attempts, 0);
    assert_eq!(entry.created_at, 300);
    assert_eq!(entry.next_attempt_at, 300);
    assert_eq!(entry.payload::<Change>().unwrap(), Change::Liked { on: true });

    let raw: serde_json::Value = serde_json::from_str(&entry.payload_json).unwrap();
    assert_eq!(raw.get("version").and_then(serde_json::Value::as_u64), Some(1));
    assert!(raw.get("payload").is_some());
}

#[tokio::test]
async fn late_answer_hurts_nobody() {
    let db = open().await;
    let source = seed_source(&db).await;
    let repo = OutboxRepo::new(db.clone());

    let like_id = repo
        .push("likes", Some("song-1"), Some(source), &Change::Liked { on: true }, 10)
        .await
        .unwrap();
    let in_flight = repo.due("likes", 10, 10).await.unwrap();
    assert_eq!(in_flight.len(), 1);
    assert_eq!(in_flight[0].id, like_id);

    let unlike_id = repo
        .push("likes", Some("song-1"), Some(source), &Change::Liked { on: false }, 20)
        .await
        .unwrap();
    assert_ne!(unlike_id, like_id);

    // The server confirms the like that was already on its way; the unlike still waits.
    repo.succeed(like_id).await.unwrap();
    let waiting = repo.due("likes", 20, 10).await.unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].id, unlike_id);
    assert_eq!(waiting[0].payload::<Change>().unwrap(), Change::Liked { on: false });

    // A late failure for the replaced entry changes nothing either.
    let late = repo.fail(like_id, retry_at(20, 1)).await.unwrap();
    assert_eq!(late, FailOutcome::Gone);
    let still_waiting = repo.due("likes", 20, 10).await.unwrap();
    assert_eq!(still_waiting.len(), 1);
    assert_eq!(still_waiting[0].id, unlike_id);
    assert_eq!(still_waiting[0].attempts, 0);
    assert_eq!(still_waiting[0].next_attempt_at, 20);

    let failed_like = repo
        .push("likes", Some("song-2"), Some(source), &Change::Liked { on: true }, 30)
        .await
        .unwrap();
    let later_unlike = repo
        .push("likes", Some("song-2"), Some(source), &Change::Liked { on: false }, 40)
        .await
        .unwrap();
    assert_eq!(
        repo.fail(failed_like, retry_at(40, 1)).await.unwrap(),
        FailOutcome::Gone
    );
    let waiting = repo.due("likes", 40, 10).await.unwrap();
    let song_two = waiting
        .iter()
        .find(|entry| entry.id == later_unlike)
        .expect("the unlike still waits");
    assert_eq!(song_two.payload::<Change>().unwrap(), Change::Liked { on: false });

    // LIB-04 writes its own raw `Outgoing` payloads into the same lane; they still read and answer fine.
    let legacy = Outgoing {
        version: VersionId(7),
        source,
        item: "legacy".to_owned(),
        field: StateField::Liked { on: true },
    };
    let legacy_json = serde_json::to_string(&legacy).unwrap();
    db.write::<()>("legacy like", move |tx| {
        tx.execute(
            "INSERT INTO outbox(lane, source_id, dedupe_key, payload_json, next_attempt_at, created_at) \
             VALUES ('likes', ?1, 'legacy', ?2, 50, 50)",
            params![source.0, legacy_json],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let waiting = repo.due("likes", 50, 10).await.unwrap();
    let legacy_entry = waiting
        .iter()
        .find(|entry| entry.dedupe_key.as_deref() == Some("legacy"))
        .expect("the legacy entry is in the lane");
    assert_eq!(legacy_entry.payload::<Outgoing>().unwrap(), legacy);
    let legacy_id = legacy_entry.id;
    repo.succeed(legacy_id).await.unwrap();
    let waiting = repo.due("likes", 50, 10).await.unwrap();
    assert!(
        waiting
            .iter()
            .all(|entry| entry.dedupe_key.as_deref() != Some("legacy"))
    );
}

#[tokio::test]
async fn change_and_entry_belong_together() {
    let db = open().await;
    let repo = OutboxRepo::new(db.clone());
    let payload = encode_payload(&Change::Liked { on: true }).unwrap();

    // The change is written, then the entry cannot be written (there is no such source).
    let change = payload.clone();
    let result = db
        .write::<()>("change then failing entry", move |tx| {
            tx.execute(
                "INSERT INTO settings(key, value_json) VALUES ('change-one', '1')",
                [],
            )?;
            OutboxRepo::push_in(tx, "likes", Some("one"), Some(SourceId(9_999)), &change, 10)?;
            Ok(())
        })
        .await;
    assert!(result.is_err(), "the entry could not be written");
    assert_eq!(setting_count(&db, "change-one").await, 0, "the change was rolled back");
    assert_eq!(outbox_count(&db).await, 0);

    // An older entry stays when replacing it and writing the change fail together.
    let old_id = repo
        .push("likes", Some("two"), None, &Change::Liked { on: false }, 20)
        .await
        .unwrap();
    let change = payload;
    let result = db
        .write::<()>("entry then failing change", move |tx| {
            OutboxRepo::push_in(tx, "likes", Some("two"), None, &change, 30)?;
            tx.execute(
                "INSERT INTO settings(key, value_json) VALUES ('change-two', '1')",
                [],
            )?;
            tx.execute(
                "INSERT INTO settings(key, value_json) VALUES ('change-two', '2')",
                [],
            )?;
            Ok(())
        })
        .await;
    assert!(result.is_err(), "the change could not be written");
    let waiting = repo.due("likes", 30, 10).await.unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].id, old_id, "the old entry came back with the rollback");
    assert_eq!(waiting[0].payload::<Change>().unwrap(), Change::Liked { on: false });
}

#[tokio::test]
async fn lanes_are_independent() {
    let db = open().await;
    let repo = OutboxRepo::new(db.clone());
    let a1 = repo
        .push("likes", Some("shared"), None, &Change::Liked { on: true }, 10)
        .await
        .unwrap();
    let a2 = repo
        .push("likes", Some("second"), None, &Change::Liked { on: false }, 10)
        .await
        .unwrap();
    let b1 = repo
        .push(
            "playlists",
            Some("shared"),
            None,
            &Change::Text {
                value: "one".to_owned(),
            },
            10,
        )
        .await
        .unwrap();
    let b2 = repo
        .push(
            "playlists",
            Some("other"),
            None,
            &Change::Text {
                value: "two".to_owned(),
            },
            10,
        )
        .await
        .unwrap();

    let likes = repo.due("likes", 10, 10).await.unwrap();
    assert_eq!(likes.iter().map(|entry| entry.id).collect::<Vec<_>>(), vec![a1, a2]);
    let lists = repo.due("playlists", 10, 10).await.unwrap();
    assert_eq!(lists.iter().map(|entry| entry.id).collect::<Vec<_>>(), vec![b1, b2]);
    assert!(repo.due("other", 10, 10).await.unwrap().is_empty());

    let first = repo.due("likes", 10, 1).await.unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].id, a1);
    assert!(repo.due("likes", 9, 10).await.unwrap().is_empty(), "not due yet");

    repo.succeed(a1).await.unwrap();
    let after = repo.due("likes", 10, 10).await.unwrap();
    assert_eq!(after.iter().map(|entry| entry.id).collect::<Vec<_>>(), vec![a2]);
    let lists = repo.due("playlists", 10, 10).await.unwrap();
    assert_eq!(
        lists.iter().map(|entry| entry.id).collect::<Vec<_>>(),
        vec![b1, b2],
        "one lane does not touch the other"
    );

    let next = retry_at(10, 1);
    let outcome = repo.fail(a2, next).await.unwrap();
    assert!(matches!(outcome, FailOutcome::Waiting { attempts: 1, .. }));
    assert!(repo.due("likes", 10, 10).await.unwrap().is_empty());
    let later = repo.due("likes", next, 10).await.unwrap();
    assert_eq!(later.iter().map(|entry| entry.id).collect::<Vec<_>>(), vec![a2]);
    assert_eq!(repo.due("playlists", 10, 10).await.unwrap().len(), 2);
}

#[tokio::test]
async fn backoff_schedule() {
    let db = open().await;
    let repo = OutboxRepo::new(db.clone());
    let created: UnixMs = 1_000_000;
    let id = repo
        .push("likes", Some("slow"), None, &Change::Liked { on: true }, created)
        .await
        .unwrap();

    let mut now = created;
    let mut notice = None;
    let mut dropped_after = 0u32;
    for failures in 1..=200u32 {
        let due = repo.due("likes", now, 10).await.unwrap();
        assert_eq!(due.len(), 1, "the entry waits for its retry");
        let entry = &due[0];
        assert_eq!(entry.id, id);
        assert_eq!(entry.attempts, failures - 1);
        assert!(
            repo.due("likes", now - 1, 10).await.unwrap().is_empty(),
            "not before the retry time"
        );
        let next = retry_at(now, failures);
        let expected_delay: UnixMs = match failures {
            1 => 5_000,
            2 => 30_000,
            3 => 300_000,
            4 => 3_600_000,
            _ => 21_600_000,
        };
        assert_eq!(next - now, expected_delay, "after {failures} failures");
        assert_eq!(retry_delay_ms(failures), u64::try_from(expected_delay).unwrap());
        match repo.fail(id, next).await.unwrap() {
            FailOutcome::Waiting { attempts, retry_at } => {
                assert_eq!(attempts, failures);
                assert_eq!(retry_at, next);
                now = next;
            }
            FailOutcome::Dropped(dropped) => {
                dropped_after = failures;
                notice = Some(dropped);
                break;
            }
            FailOutcome::Gone => panic!("the entry vanished"),
        }
    }
    let notice = notice.expect("dropped after 30 days");
    assert!(notice.dropped_at >= created + DROP_AFTER_MS, "kept for 30 days");
    assert!(notice.dropped_at - created < DROP_AFTER_MS + 6 * 60 * 60 * 1000);
    assert_eq!(notice.id, id);
    assert_eq!(notice.lane, "likes");
    assert_eq!(notice.dedupe_key.as_deref(), Some("slow"));
    assert_eq!(notice.attempts, dropped_after);
    assert_eq!(outbox_count(&db).await, 0);
    assert!(
        repo.due("likes", notice.dropped_at, 10)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn survives_restart_between_send_and_ack() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outbox.db");
    let config = || DbConfig {
        location: DbLocation::File(path.clone()),
        readers: 1,
    };

    let db = Db::open(config(), FakeRuntime::new()).await.unwrap();
    let repo = OutboxRepo::new(db.clone());
    let id = repo
        .push("likes", Some("song"), None, &Change::Liked { on: true }, 100)
        .await
        .unwrap();
    let sent = repo.due("likes", 100, 10).await.unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].id, id);
    // The app dies after sending and before the answer arrives.
    drop(db);

    let db = Db::open(config(), FakeRuntime::new()).await.unwrap();
    let repo = OutboxRepo::new(db.clone());
    let again = repo.due("likes", 100, 10).await.unwrap();
    assert_eq!(again.len(), 1, "the entry was not lost");
    assert_eq!(again[0].id, id);
    assert_eq!(again[0].payload::<Change>().unwrap(), Change::Liked { on: true });
    repo.succeed(id).await.unwrap();
    assert!(repo.due("likes", 100, 10).await.unwrap().is_empty());
    drop(db);

    let db = Db::open(config(), FakeRuntime::new()).await.unwrap();
    let repo = OutboxRepo::new(db);
    assert!(
        repo.due("likes", 100, 10).await.unwrap().is_empty(),
        "the acknowledgement survives too"
    );
}

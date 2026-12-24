//! Queues survive restarts and stay cheap to edit.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::time::{Duration, Instant};

use au_contracts::engine::{ItemOrigin, QueueEntry, RepeatMode, ShuffleMode};
use au_contracts::error::ErrorCode;
use au_contracts::ids::{AlbumId, ArtistId, QueueId, TrackId};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::queues::{LoadedQueue, QueueItems, QueueRepo, QueueSlot};
use au_testkit::FakeRuntime;
use rusqlite::params;

struct Fixture {
    album: AlbumId,
    artist: ArtistId,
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
    db.write::<Fixture>("seed queue fixtures", move |tx| {
        tx.execute(
            "INSERT INTO artists(name, sort_name, match_key) VALUES ('Artist', 'Artist', 'artist')",
            [],
        )?;
        let artist = ArtistId(tx.last_insert_rowid());
        tx.execute(
            "INSERT INTO albums(title, sort_title, match_key, artist_id, added_at) VALUES ('Album', 'Album', 'album', ?1, 0)",
            [artist.0],
        )?;
        let album = AlbumId(tx.last_insert_rowid());
        let mut insert_track = tx.prepare(
            "INSERT INTO tracks(title, sort_title, duration_ms, match_key, added_at, album_id) VALUES (?1, ?1, ?2, ?3, 0, ?4)",
        )?;
        let mut insert_artist =
            tx.prepare("INSERT INTO track_artists(track_id, position, artist_id) VALUES (?1, 0, ?2)")?;
        let mut insert_state =
            tx.prepare("INSERT INTO track_state(track_id, rating, last_played_at) VALUES (?1, ?2, ?3)")?;
        let mut tracks = Vec::with_capacity(count);
        for index in 0..count {
            let title = format!("Song {index}");
            let duration = 1_000 + u32::try_from(index).unwrap_or(0);
            let key = format!("key{index}");
            insert_track.execute(params![title, duration, key, album.0])?;
            let track = TrackId(tx.last_insert_rowid());
            insert_artist.execute(params![track.0, artist.0])?;
            if index == 0 {
                insert_state.execute(params![track.0, 5u8, 123_456i64])?;
            }
            tracks.push(track);
        }
        Ok(Fixture { album, artist, tracks })
    })
    .await
    .unwrap()
}

fn slot(ordinal: u32, track: TrackId, origin: ItemOrigin) -> QueueSlot {
    QueueSlot {
        ordinal,
        entry: QueueEntry {
            track,
            album: None,
            artist: None,
            duration_ms: 1_000,
            origin,
            rating: None,
            last_played_at: None,
        },
    }
}

fn active_ids(queues: &[LoadedQueue]) -> Vec<QueueId> {
    queues
        .iter()
        .filter(|queue| queue.active)
        .map(|queue| queue.id)
        .collect()
}

#[tokio::test]
async fn queue_state_survives_roundtrip() {
    let db = open().await;
    let fixture = fill(&db, 3).await;
    let repo = QueueRepo::new(db.clone());
    let id = repo.create("Gym".into(), "dumbbell".into(), 10).await.unwrap();
    let items = QueueItems {
        base: vec![
            slot(7, fixture.tracks[0], ItemOrigin::UserNext),
            slot(3, fixture.tracks[1], ItemOrigin::Autoplay),
            slot(9, fixture.tracks[2], ItemOrigin::Context),
        ],
        play: vec![9, 7, 3],
        current: Some(7),
        position_ms: 4_321,
        shuffle: ShuffleMode::Tracks,
        repeat: RepeatMode::All,
        seed: u64::MAX - 5,
        speed: 1.25,
    };
    repo.save_items(id, items, 20).await.unwrap();
    let loaded = repo.load_all().await.unwrap();
    assert_eq!(loaded.len(), 1);
    let queue = &loaded[0];
    assert_eq!(queue.id, id);
    assert_eq!(queue.name, "Gym");
    assert_eq!(queue.icon, "dumbbell");
    assert!(queue.active);
    assert_eq!(
        queue.base.iter().map(|slot| slot.ordinal).collect::<Vec<_>>(),
        vec![7, 3, 9]
    );
    assert_eq!(queue.base[0].entry.track, fixture.tracks[0]);
    assert_eq!(queue.base[0].entry.album, Some(fixture.album));
    assert_eq!(queue.base[0].entry.artist, Some(fixture.artist));
    assert_eq!(queue.base[0].entry.duration_ms, 1_000);
    assert_eq!(queue.base[0].entry.origin, ItemOrigin::UserNext);
    assert_eq!(queue.base[0].entry.rating, Some(5));
    assert_eq!(queue.base[0].entry.last_played_at, Some(123_456));
    assert_eq!(queue.base[1].entry.origin, ItemOrigin::Autoplay);
    assert_eq!(queue.base[2].entry.origin, ItemOrigin::Context);
    assert_eq!(queue.play, vec![9, 7, 3]);
    assert_eq!(queue.current, Some(7));
    assert_eq!(queue.position_ms, 4_321);
    assert_eq!(queue.shuffle, ShuffleMode::Tracks);
    assert_eq!(queue.repeat, RepeatMode::All);
    assert_eq!(queue.seed, u64::MAX - 5);
    assert!((queue.speed - 1.25).abs() < f32::EPSILON);
    assert_eq!(queue.updated_at, 20);
}

#[tokio::test]
async fn exactly_one_active_queue() {
    let db = open().await;
    let repo = QueueRepo::new(db.clone());
    let first = repo.create("First".into(), "one".into(), 1).await.unwrap();
    let second = repo.create("Second".into(), "two".into(), 2).await.unwrap();
    let third = repo.create("Third".into(), "three".into(), 3).await.unwrap();
    let queues = repo.load_all().await.unwrap();
    assert_eq!(active_ids(&queues), vec![third]);
    assert_eq!(queues.len(), 3);

    repo.rename(second, "Renamed".into(), 4).await.unwrap();
    let queues = repo.load_all().await.unwrap();
    assert_eq!(
        queues
            .iter()
            .find(|queue| queue.id == second)
            .map(|queue| queue.name.as_str()),
        Some("Renamed")
    );

    repo.delete(third).await.unwrap();
    let queues = repo.load_all().await.unwrap();
    assert_eq!(
        active_ids(&queues),
        vec![second],
        "the newest remaining queue becomes active"
    );
    assert_eq!(queues.len(), 2);

    repo.delete(first).await.unwrap();
    let queues = repo.load_all().await.unwrap();
    assert_eq!(active_ids(&queues), vec![second]);

    let error = repo.delete(second).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Conflict);
    let queues = repo.load_all().await.unwrap();
    assert_eq!(queues.len(), 1);
    assert_eq!(active_ids(&queues), vec![second]);
    assert_eq!(repo.delete(QueueId(999)).await.unwrap_err().code, ErrorCode::NotFound);
}

#[tokio::test]
async fn position_save_is_small() {
    let db = open().await;
    let fixture = fill(&db, 2).await;
    let repo = QueueRepo::new(db.clone());
    let id = repo.create("Queue".into(), "icon".into(), 1).await.unwrap();
    repo.save_items(
        id,
        QueueItems {
            base: vec![
                slot(0, fixture.tracks[0], ItemOrigin::Context),
                slot(1, fixture.tracks[1], ItemOrigin::Context),
            ],
            play: vec![0, 1],
            current: Some(0),
            position_ms: 0,
            shuffle: ShuffleMode::Off,
            repeat: RepeatMode::Off,
            seed: 0,
            speed: 1.0,
        },
        2,
    )
    .await
    .unwrap();
    db.write::<()>("audit queue items", |tx| {
        tx.execute_batch(
            "CREATE TABLE queue_item_changes (kind TEXT NOT NULL);
             CREATE TRIGGER audit_qi_insert AFTER INSERT ON queue_items BEGIN INSERT INTO queue_item_changes(kind) VALUES ('insert'); END;
             CREATE TRIGGER audit_qi_update AFTER UPDATE ON queue_items BEGIN INSERT INTO queue_item_changes(kind) VALUES ('update'); END;
             CREATE TRIGGER audit_qi_delete AFTER DELETE ON queue_items BEGIN INSERT INTO queue_item_changes(kind) VALUES ('delete'); END;",
        )
    })
    .await
    .unwrap();
    for step in 0..1_000u32 {
        repo.save_position(id, step % 2, step * 10).await.unwrap();
    }
    let changes: u32 = db
        .read(|conn| conn.query_row("SELECT COUNT(*) FROM queue_item_changes", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(changes, 0, "saving the position must not rewrite queue_items");
    let loaded = repo.load_all().await.unwrap();
    assert_eq!(loaded[0].current, Some(999 % 2));
    assert_eq!(loaded[0].position_ms, 9_990);
    let count: u32 = db
        .read(move |conn| {
            conn.query_row("SELECT COUNT(*) FROM queue_items WHERE queue_id = ?1", [id.0], |row| {
                row.get(0)
            })
        })
        .await
        .unwrap();
    assert_eq!(count, 2);
}

#[tokio::test]
async fn gone_current_advances_in_play_order() {
    let db = open().await;
    let fixture = fill(&db, 12).await;
    let repo = QueueRepo::new(db.clone());
    // Current ordinal, which of the three tracks is deleted, the new current, the new position, and the remaining play order.
    type Case = (u32, usize, Option<u32>, u32, [u32; 2]);
    let cases: [Case; 4] = [
        (10, 0, Some(30), 0, [30, 20]),   // first in play order
        (30, 2, Some(20), 0, [10, 20]),   // middle
        (20, 1, None, 0, [10, 30]),       // last
        (10, 1, Some(10), 777, [10, 30]), // another entry is gone: current stays
    ];
    let mut queues = Vec::new();
    for (index, &(current, _, _, _, _)) in cases.iter().enumerate() {
        let queue = repo.create(format!("Queue {index}"), "icon".into(), 10).await.unwrap();
        let base = vec![
            slot(10, fixture.tracks[index * 3], ItemOrigin::Context),
            slot(20, fixture.tracks[index * 3 + 1], ItemOrigin::Context),
            slot(30, fixture.tracks[index * 3 + 2], ItemOrigin::Context),
        ];
        repo.save_items(
            queue,
            QueueItems {
                base,
                play: vec![10, 30, 20],
                current: Some(current),
                position_ms: 777,
                shuffle: ShuffleMode::Off,
                repeat: RepeatMode::Off,
                seed: 0,
                speed: 1.0,
            },
            20,
        )
        .await
        .unwrap();
        queues.push(queue);
    }

    for (index, &(_, track_index, expected, expected_position, expected_play)) in cases.iter().enumerate() {
        let queue = queues[index];
        let track_id = fixture.tracks[index * 3 + track_index].0;
        db.write::<()>("delete track", move |tx| {
            tx.execute("DELETE FROM tracks WHERE id = ?1", [track_id])?;
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(expected_play.len(), 2);
        let (stored_current, stored_position): (Option<u32>, u32) = db
            .read(move |conn| {
                conn.query_row(
                    "SELECT current_ordinal, position_ms FROM queues WHERE id = ?1",
                    [queue.0],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
            })
            .await
            .unwrap();
        assert_eq!(stored_current, expected, "case {index}");
        assert_eq!(stored_position, expected_position, "case {index}");

        let loaded = repo.load_all().await.unwrap();
        let found = loaded.iter().find(|loaded| loaded.id == queue).unwrap();
        assert_eq!(found.current, expected, "case {index}");
        assert_eq!(found.position_ms, expected_position, "case {index}");
        assert_eq!(found.play, expected_play.to_vec(), "case {index}");
        assert_eq!(found.base.len(), 2, "case {index}");
        assert!(
            found.base.iter().all(|slot| slot.ordinal != [10, 20, 30][track_index]),
            "case {index}"
        );
    }
}

#[tokio::test]
async fn ten_thousand_song_queue_loads_fast() {
    let db = open().await;
    let fixture = fill(&db, 10_000).await;
    let repo = QueueRepo::new(db.clone());
    let id = repo.create("Big".into(), "icon".into(), 1).await.unwrap();
    let count = u32::try_from(fixture.tracks.len()).unwrap();
    let base = fixture
        .tracks
        .iter()
        .enumerate()
        .map(|(index, &track)| QueueSlot {
            ordinal: u32::try_from(index).unwrap(),
            entry: QueueEntry {
                track,
                album: None,
                artist: None,
                duration_ms: 1_000,
                origin: ItemOrigin::Context,
                rating: None,
                last_played_at: None,
            },
        })
        .collect::<Vec<_>>();
    let play = (0..count).rev().collect::<Vec<_>>();
    repo.save_items(
        id,
        QueueItems {
            base,
            play: play.clone(),
            current: Some(play[0]),
            position_ms: 42,
            shuffle: ShuffleMode::Tracks,
            repeat: RepeatMode::All,
            seed: 7,
            speed: 1.0,
        },
        2,
    )
    .await
    .unwrap();

    let started = Instant::now();
    let loaded = repo.load_all().await.unwrap();
    let elapsed = started.elapsed();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].base.len(), 10_000);
    assert_eq!(loaded[0].play.len(), 10_000);
    assert_eq!(loaded[0].base[0].entry.track, fixture.tracks[0]);
    assert_eq!(loaded[0].play[0], 9_999);
    assert_eq!(loaded[0].current, Some(9_999));
    assert_eq!(loaded[0].position_ms, 42);
    if !cfg!(debug_assertions) {
        assert!(
            elapsed < Duration::from_millis(30),
            "loading a 10 000 song queue took {elapsed:?}"
        );
    }
}

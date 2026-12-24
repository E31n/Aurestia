//! The state and settings repositories.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::audio::{EqCurve, GainMode};
use au_contracts::engine::{DeviceProfile, EqOrigin, EqProfile, Quality, SettingKey, StatsRange};
use au_contracts::error::ErrorCode;
use au_contracts::home::{HomeDoc, SkinRef};
use au_contracts::ids::{BookmarkId, EqProfileId, PresetId, SourceId, TrackId, VersionId, WidgetId};
use au_contracts::library::{Outgoing, StateField};
use au_contracts::widget::Permission;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::settings::{SettingsRepo, WidgetRecord};
use au_store::state::{PlayRecord, StateKind, StateRepo};
use au_testkit::FakeRuntime;
use rusqlite::{OptionalExtension, params};
use serde_json::json;

const DAY_MS: i64 = 86_400_000;
const HOUR_MS: i64 = 3_600_000;
const MINUTE_MS: i64 = 60_000;

type OutboxRow = (i64, String, i64, String, String, i64, i64);

async fn memory_db() -> Db {
    Db::open(
        DbConfig {
            location: DbLocation::Memory,
            readers: 2,
        },
        FakeRuntime::new(),
    )
    .await
    .unwrap()
}

struct SeedTrack {
    title: String,
    duration_ms: u32,
    album: Option<String>,
    artist: Option<String>,
    versions: Vec<(usize, String)>,
}

impl SeedTrack {
    fn new(title: impl Into<String>, duration_ms: u32, source: usize, item: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            duration_ms,
            album: None,
            artist: None,
            versions: vec![(source, item.into())],
        }
    }

    fn with_versions(mut self, versions: &[(usize, &str)]) -> Self {
        self.versions = versions
            .iter()
            .map(|(source, item)| (*source, (*item).to_owned()))
            .collect();
        self
    }

    fn with_album(mut self, album: &str) -> Self {
        self.album = Some(album.to_owned());
        self
    }

    fn with_artist(mut self, artist: &str) -> Self {
        self.artist = Some(artist.to_owned());
        self
    }
}

struct Seeded {
    sources: Vec<SourceId>,
    tracks: Vec<TrackId>,
    versions: Vec<Vec<VersionId>>,
}

async fn seed(db: &Db, source_names: &[&str], tracks: Vec<SeedTrack>) -> Seeded {
    let source_names: Vec<String> = source_names
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    db.write("test.seed", move |tx| {
        let mut sources = Vec::new();
        for name in &source_names {
            tx.execute(
                "INSERT INTO sources(kind, name, created_at) VALUES ('subsonic', ?1, 0)",
                [name],
            )?;
            sources.push(SourceId(tx.last_insert_rowid()));
        }
        let mut track_ids = Vec::new();
        let mut versions = Vec::new();
        for (index, track) in tracks.iter().enumerate() {
            let album_id: Option<i64> = match &track.album {
                Some(title) => {
                    let existing: Option<i64> = tx
                        .query_row(
                            "SELECT id FROM albums WHERE title = ?1 ORDER BY id LIMIT 1",
                            [title],
                            |row| row.get(0),
                        )
                        .optional()?;
                    match existing {
                        Some(id) => Some(id),
                        None => {
                            let key = format!("album:{title}");
                            tx.execute(
                                "INSERT INTO albums(title, sort_title, match_key, added_at) VALUES (?1, ?1, ?2, 0)",
                                params![title, key],
                            )?;
                            Some(tx.last_insert_rowid())
                        }
                    }
                }
                None => None,
            };
            let artist_id: Option<i64> = match &track.artist {
                Some(name) => {
                    let existing: Option<i64> = tx
                        .query_row(
                            "SELECT id FROM artists WHERE name = ?1 ORDER BY id LIMIT 1",
                            [name],
                            |row| row.get(0),
                        )
                        .optional()?;
                    match existing {
                        Some(id) => Some(id),
                        None => {
                            let key = format!("artist:{name}");
                            tx.execute(
                                "INSERT INTO artists(name, sort_name, match_key) VALUES (?1, ?1, ?2)",
                                params![name, key],
                            )?;
                            Some(tx.last_insert_rowid())
                        }
                    }
                }
                None => None,
            };
            let title = track.title.as_str();
            let match_key = format!("track:{index}:{title}");
            tx.execute(
                "INSERT INTO tracks(title, sort_title, duration_ms, album_id, match_key, added_at) VALUES (?1, ?1, ?2, ?3, ?4, 0)",
                params![title, track.duration_ms, album_id, match_key],
            )?;
            let track_id = TrackId(tx.last_insert_rowid());
            track_ids.push(track_id);
            if let Some(artist_id) = artist_id {
                tx.execute(
                    "INSERT INTO track_artists(track_id, position, artist_id) VALUES (?1, 0, ?2)",
                    params![track_id.0, artist_id],
                )?;
            }
            let mut track_versions = Vec::new();
            for (position, (source_index, item)) in track.versions.iter().enumerate() {
                let source = sources[*source_index];
                tx.execute(
                    "INSERT INTO track_versions(track_id, source_id, item, title, album_id, duration_ms, meta_json, codec, joined) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, '{}', 'flac', ?7)",
                    params![
                        track_id.0,
                        source.0,
                        item.as_str(),
                        title,
                        album_id,
                        track.duration_ms,
                        (position + 1) as i64
                    ],
                )?;
                track_versions.push(VersionId(tx.last_insert_rowid()));
            }
            versions.push(track_versions);
        }
        Ok(Seeded {
            sources,
            tracks: track_ids,
            versions,
        })
    })
    .await
    .unwrap()
}

async fn track_state(db: &Db, track: TrackId) -> (bool, Option<u8>, u32, u32, Option<i64>) {
    db.read(move |conn| {
        let state = conn
            .query_row(
                "SELECT liked, rating, play_count, skip_count, last_played_at FROM track_state WHERE track_id = ?1",
                [track.0],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)? != 0,
                        row.get::<_, Option<u8>>(1)?,
                        row.get::<_, u32>(2)?,
                        row.get::<_, u32>(3)?,
                        row.get::<_, Option<i64>>(4)?,
                    ))
                },
            )
            .optional()?;
        Ok(state.unwrap_or((false, None, 0, 0, None)))
    })
    .await
    .unwrap()
}

async fn version_state_row(db: &Db, version: VersionId, field: &str) -> (Option<i64>, Option<i64>, Option<i64>) {
    let field = field.to_owned();
    db.read(move |conn| {
        let row = conn
            .query_row(
                "SELECT seen, base, base_at FROM version_state WHERE version_id = ?1 AND field = ?2",
                params![version.0, field],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        Ok(row.unwrap_or((None, None, None)))
    })
    .await
    .unwrap()
}

async fn outbox_rows(db: &Db) -> Vec<OutboxRow> {
    db.read(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, lane, source_id, dedupe_key, payload_json, next_attempt_at, created_at FROM outbox ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })?;
        let mut all: Vec<OutboxRow> = Vec::new();
        for row in rows {
            all.push(row?);
        }
        Ok(all)
    })
    .await
    .unwrap()
}

async fn outbox_count(db: &Db) -> i64 {
    db.read(|conn| conn.query_row("SELECT count(*) FROM outbox", [], |row| row.get::<_, i64>(0)))
        .await
        .unwrap()
}

async fn outbox_entry(db: &Db, source: SourceId, item: &str, field: StateField) -> Option<i64> {
    let item = item.to_owned();
    let rows: Vec<(i64, String)> = db
        .read(move |conn| {
            let mut stmt = conn.prepare("SELECT id, payload_json FROM outbox WHERE source_id = ?1 ORDER BY id")?;
            let rows = stmt.query_map([source.0], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut all = Vec::new();
            for row in rows {
                all.push(row?);
            }
            Ok(all)
        })
        .await
        .unwrap();
    for (id, payload) in rows {
        if let Ok(entry) = serde_json::from_str::<Outgoing>(&payload)
            && entry.source == source
            && entry.item == item
            && entry.field == field
        {
            return Some(id);
        }
    }
    None
}

#[tokio::test]
async fn play_counts_after_threshold() {
    let db = memory_db().await;
    let seeded = seed(
        &db,
        &["Server"],
        vec![
            SeedTrack::new("Short", 200_000, 0, "short"),
            SeedTrack::new("Long", 600_000, 0, "long"),
        ],
    )
    .await;
    let short = seeded.tracks[0];
    let long = seeded.tracks[1];
    let source = seeded.sources[0];
    let repo = StateRepo::new(db.clone());
    let play = |track: TrackId, played_ms: u32, completed: bool| PlayRecord {
        track,
        source: Some(source),
        started_at: 1_000,
        played_ms,
        completed,
        device: "test".to_owned(),
    };

    repo.record_play(play(short, 99_999, true)).await.unwrap();
    let state = track_state(&db, short).await;
    assert_eq!(state.2, 0, "one millisecond short of half");
    repo.record_play(play(short, 100_000, false)).await.unwrap();
    let state = track_state(&db, short).await;
    assert_eq!(state.2, 1, "half of a short track counts as a play");
    assert_eq!(state.3, 0, "past 30 s is no skip");

    repo.record_play(play(long, 239_999, true)).await.unwrap();
    let state = track_state(&db, long).await;
    assert_eq!(state.2, 0, "one millisecond short of four minutes");
    repo.record_play(play(long, 240_000, false)).await.unwrap();
    let state = track_state(&db, long).await;
    assert_eq!(state.2, 1, "four minutes of a long track counts");

    repo.record_play(play(short, 29_999, false)).await.unwrap();
    let state = track_state(&db, short).await;
    assert_eq!(state.3, 1, "less than 30 s and skipped");
    repo.record_play(play(short, 30_000, false)).await.unwrap();
    repo.record_play(play(short, 10_000, true)).await.unwrap();
    let state = track_state(&db, short).await;
    assert_eq!(state.3, 1, "30 s and a completed play are no skip");

    let rows: i64 = db
        .read(|conn| conn.query_row("SELECT count(*) FROM plays", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(rows, 7, "every finished play is in the history");
}

#[tokio::test]
async fn history_is_newest_first_and_paged() {
    let db = memory_db().await;
    let seeded = seed(
        &db,
        &["Server"],
        vec![SeedTrack::new("Song", 200_000, 0, "song")],
    )
    .await;
    let track = seeded.tracks[0];
    let repo = StateRepo::new(db.clone());
    for (started_at, played_ms, completed, device) in [
        (100, 10_000, false, "one"),
        (300, 30_000, true, "two"),
        (200, 20_000, false, "three"),
        (500, 50_000, true, "four"),
        (400, 40_000, false, "five"),
    ] {
        repo.record_play(PlayRecord {
            track,
            source: Some(seeded.sources[0]),
            started_at,
            played_ms,
            completed,
            device: device.to_owned(),
        })
        .await
        .unwrap();
    }

    let page = repo.history(0, 2).await.unwrap();
    assert_eq!(page.total, 5);
    assert_eq!(page.offset, 0);
    let starts: Vec<i64> = page.items.iter().map(|item| item.started_at).collect();
    assert_eq!(starts, vec![500, 400]);
    assert_eq!(page.items[0].track, track);
    assert_eq!(page.items[0].source, Some(seeded.sources[0]));
    assert_eq!(page.items[0].played_ms, 50_000);
    assert!(page.items[0].completed);
    assert_eq!(page.items[0].device, "four");

    let next = repo.history(2, 2).await.unwrap();
    assert_eq!(next.total, 5);
    assert_eq!(next.offset, 2);
    let starts: Vec<i64> = next.items.iter().map(|item| item.started_at).collect();
    assert_eq!(starts, vec![300, 200]);

    let last = repo.history(4, 2).await.unwrap();
    assert_eq!(last.total, 5);
    let starts: Vec<i64> = last.items.iter().map(|item| item.started_at).collect();
    assert_eq!(starts, vec![100]);
}

#[tokio::test]
async fn change_and_entries_are_one() {
    let db = memory_db().await;
    let mut specs: Vec<SeedTrack> = (0..200)
        .map(|index| {
            SeedTrack::new(
                format!("Song {index}"),
                180_000,
                0,
                format!("item-{index}"),
            )
        })
        .collect();
    specs.push(SeedTrack::new("Extra", 180_000, 0, "extra"));
    specs.push(
        SeedTrack::new("Duo", 180_000, 0, "duo-a").with_versions(&[(0, "duo-a"), (1, "duo-b")]),
    );
    let seeded = seed(&db, &["A", "B"], specs).await;
    let repo = StateRepo::new(db.clone());
    let source_a = seeded.sources[0];
    let source_b = seeded.sources[1];
    let targets: Vec<TrackId> = seeded.tracks[..200].to_vec();
    let extra = seeded.tracks[200];
    let duo = seeded.tracks[201];
    let duo_a = seeded.versions[201][0];
    let duo_b = seeded.versions[201][1];
    let liked = StateField::Liked { on: true };
    let unliked = StateField::Liked { on: false };

    let make_out = |tracks: &[TrackId]| -> Vec<Outgoing> {
        (0..tracks.len())
            .map(|index| Outgoing {
                version: seeded.versions[index][0],
                source: source_a,
                item: format!("item-{index}"),
                field: liked,
            })
            .collect()
    };

    // One stale entry means the whole change is refused and nothing is written.
    let mut bad = make_out(&targets);
    bad[199] = Outgoing {
        version: seeded.versions[200][0],
        source: source_a,
        item: "extra".to_owned(),
        field: liked,
    };
    let err = repo
        .set_state(targets.clone(), liked, bad, 10)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    for &track in &targets {
        let state = track_state(&db, track).await;
        assert!(!state.0, "a conflict writes nothing");
    }
    assert_eq!(outbox_count(&db).await, 0);

    let mut missing = targets.clone();
    missing.push(TrackId(999_999));
    let err = repo
        .set_state(missing, liked, make_out(&targets), 10)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert_eq!(outbox_count(&db).await, 0);

    let out = make_out(&targets);
    repo.set_state(targets.clone(), liked, out.clone(), 100)
        .await
        .unwrap();
    for &track in &targets {
        let state = track_state(&db, track).await;
        assert!(state.0);
        assert_eq!(state.4, Some(100), "liked_at is the caller's time");
    }
    let rows = outbox_rows(&db).await;
    assert_eq!(rows.len(), 200);
    assert_eq!(rows[0].1, "likes");
    assert_eq!(rows[0].2, source_a.0);
    assert_eq!(rows[0].5, 100);
    assert_eq!(rows[0].6, 100);
    let payload: Outgoing = serde_json::from_str(&rows[0].4).unwrap();
    assert_eq!(payload, out[0]);

    // `take` changes the app's value and the base, and queues entries only for the other versions.
    let out_both = vec![
        Outgoing {
            version: duo_a,
            source: source_a,
            item: "duo-a".to_owned(),
            field: liked,
        },
        Outgoing {
            version: duo_b,
            source: source_b,
            item: "duo-b".to_owned(),
            field: liked,
        },
    ];
    repo.take(duo_a, liked, out_both.clone(), 200).await.unwrap();
    let state = track_state(&db, duo).await;
    assert!(state.0, "take changes the app's value");
    assert_eq!(
        version_state_row(&db, duo_a, "liked").await,
        (Some(1), Some(1), Some(200))
    );
    let rows = outbox_rows(&db).await;
    assert_eq!(rows.len(), 201);
    assert!(rows.iter().any(|row| row.3.ends_with("duo-b")));
    assert!(!rows.iter().any(|row| row.3.ends_with("duo-a")));

    let bad_take = vec![
        Outgoing {
            version: duo_a,
            source: source_a,
            item: "duo-a".to_owned(),
            field: unliked,
        },
        Outgoing {
            version: seeded.versions[0][0],
            source: source_a,
            item: "item-0".to_owned(),
            field: unliked,
        },
    ];
    let err = repo.take(duo_a, unliked, bad_take, 300).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    let state = track_state(&db, duo).await;
    assert!(state.0, "a conflict changes nothing");
    assert_eq!(outbox_count(&db).await, 201);

    let stars = StateField::Rating { stars: Some(4) };
    let out_rating = vec![
        Outgoing {
            version: duo_a,
            source: source_a,
            item: "duo-a".to_owned(),
            field: stars,
        },
        Outgoing {
            version: duo_b,
            source: source_b,
            item: "duo-b".to_owned(),
            field: stars,
        },
    ];
    repo.take(duo_a, stars, out_rating, 250).await.unwrap();
    let state = track_state(&db, duo).await;
    assert_eq!(state.1, Some(4));
    assert_eq!(
        version_state_row(&db, duo_a, "rating").await,
        (Some(4), Some(4), Some(250))
    );

    // Confirmation counts only for the entry that still waits.
    let out_unlike = vec![
        Outgoing {
            version: duo_a,
            source: source_a,
            item: "duo-a".to_owned(),
            field: unliked,
        },
        Outgoing {
            version: duo_b,
            source: source_b,
            item: "duo-b".to_owned(),
            field: unliked,
        },
    ];
    repo.set_state(vec![duo], unliked, out_unlike, 300).await.unwrap();
    let old_a = outbox_entry(&db, source_a, "duo-a", unliked)
        .await
        .expect("duo-a unliked entry");
    let old_b = outbox_entry(&db, source_b, "duo-b", unliked)
        .await
        .expect("duo-b unliked entry");

    let out_like = vec![
        Outgoing {
            version: duo_a,
            source: source_a,
            item: "duo-a".to_owned(),
            field: liked,
        },
        Outgoing {
            version: duo_b,
            source: source_b,
            item: "duo-b".to_owned(),
            field: liked,
        },
    ];
    repo.set_state(vec![duo], liked, out_like, 400).await.unwrap();
    let fresh_a = outbox_entry(&db, source_a, "duo-a", liked)
        .await
        .expect("fresh duo-a like");
    let fresh_b = outbox_entry(&db, source_b, "duo-b", liked)
        .await
        .expect("fresh duo-b like");
    assert_ne!(fresh_a, old_a, "a new change gets a new outbox id");
    assert_ne!(fresh_b, old_b);
    assert!(outbox_entry(&db, source_a, "duo-a", unliked).await.is_none());

    repo.confirmed(old_a, duo_a, unliked, 500).await.unwrap();
    assert_eq!(
        version_state_row(&db, duo_a, "liked").await,
        (Some(1), Some(1), Some(200)),
        "an answer to an older entry changes nothing"
    );
    assert!(outbox_entry(&db, source_a, "duo-a", liked).await.is_some());
    repo.confirmed(fresh_a, duo_a, liked, 600).await.unwrap();
    assert_eq!(
        version_state_row(&db, duo_a, "liked").await,
        (Some(1), Some(1), Some(600)),
        "the waiting entry sets the base"
    );
    assert!(outbox_entry(&db, source_a, "duo-a", liked).await.is_none());
    assert!(outbox_entry(&db, source_b, "duo-b", liked).await.is_some());

    // When the file belongs to another track with another app value, the base is forgotten.
    repo.set_state(vec![extra], liked, Vec::new(), 700).await.unwrap();
    let state = track_state(&db, extra).await;
    assert!(state.0);
    let out_a = vec![Outgoing {
        version: duo_a,
        source: source_a,
        item: "duo-a".to_owned(),
        field: unliked,
    }];
    repo.set_state(vec![duo], unliked, out_a, 800).await.unwrap();
    let waiting_a = outbox_entry(&db, source_a, "duo-a", unliked)
        .await
        .expect("duo-a unlike waits");
    db.write("test.move", move |tx| {
        tx.execute(
            "UPDATE track_versions SET track_id = ?1 WHERE id = ?2",
            params![extra.0, duo_a.0],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    repo.confirmed(waiting_a, duo_a, unliked, 900).await.unwrap();
    assert_eq!(
        version_state_row(&db, duo_a, "liked").await,
        (Some(1), None, Some(900)),
        "the base is forgotten when the app has another value"
    );
    assert!(outbox_entry(&db, source_a, "duo-a", unliked).await.is_none());
}

#[tokio::test]
async fn late_plays_are_harmless() {
    let db = memory_db().await;
    let seeded = seed(
        &db,
        &["Server"],
        vec![SeedTrack::new("Gone", 100_000, 0, "gone")],
    )
    .await;
    let track = seeded.tracks[0];
    db.write("test.delete", move |tx| {
        tx.execute("DELETE FROM tracks WHERE id = ?1", [track.0])?;
        Ok(())
    })
    .await
    .unwrap();
    let repo = StateRepo::new(db.clone());
    let err = repo
        .record_play(PlayRecord {
            track,
            source: Some(seeded.sources[0]),
            started_at: 1,
            played_ms: 100_000,
            completed: true,
            device: "pc".to_owned(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    let plays: i64 = db
        .read(|conn| conn.query_row("SELECT count(*) FROM plays", [], |row| row.get(0)))
        .await
        .unwrap();
    let states: i64 = db
        .read(|conn| conn.query_row("SELECT count(*) FROM track_state", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(plays, 0);
    assert_eq!(states, 0);
}

#[tokio::test]
async fn streak_uses_local_days() {
    let db = memory_db().await;
    let seeded = seed(
        &db,
        &["Server"],
        vec![SeedTrack::new("Night", 200_000, 0, "night")],
    )
    .await;
    let repo = StateRepo::new(db.clone());
    let day = 20_000i64;
    let offset_min = 120i32;
    let offset_ms = i64::from(offset_min) * MINUTE_MS;
    let before_midnight = day * DAY_MS + 23 * HOUR_MS + 50 * MINUTE_MS - offset_ms;
    let after_midnight = (day + 1) * DAY_MS + 10 * MINUTE_MS - offset_ms;
    let now = after_midnight + MINUTE_MS;
    for started_at in [before_midnight, after_midnight] {
        repo.record_play(PlayRecord {
            track: seeded.tracks[0],
            source: Some(seeded.sources[0]),
            started_at,
            played_ms: 200_000,
            completed: true,
            device: "pc".to_owned(),
        })
        .await
        .unwrap();
    }
    let report = repo
        .stats(StatsRange::All, now, move |_| offset_min)
        .await
        .unwrap();
    assert_eq!(report.plays, 2);
    assert_eq!(report.streak_days, 2, "23:50 and 00:10 are two local days");
    assert_eq!(report.by_hour[23], 200_000);
    assert_eq!(report.by_hour[0], 200_000);
    assert_eq!(report.by_hour.iter().sum::<u64>(), 400_000);
    assert_eq!(report.by_day.len(), 2);
    assert_eq!(report.by_day[0].day, 20241004);
    assert_eq!(report.by_day[1].day, 20241005);
}

#[tokio::test]
async fn to_compare_shows_values_base_and_waiting() {
    let db = memory_db().await;
    let seeded = seed(
        &db,
        &["A", "B"],
        vec![SeedTrack::new("Song", 200_000, 0, "a1").with_versions(&[(0, "a1"), (1, "b1")])],
    )
    .await;
    let track = seeded.tracks[0];
    let a = seeded.versions[0][0];
    let b = seeded.versions[0][1];
    let repo = StateRepo::new(db.clone());
    db.write("test.scan", move |tx| {
        tx.execute(
            "INSERT INTO version_state(version_id, field, seen, base, base_at) VALUES (?1, 'liked', 1, NULL, NULL)",
            [a.0],
        )?;
        tx.execute(
            "INSERT INTO version_state(version_id, field, seen, base, base_at) VALUES (?1, 'rating', 3, 3, 10)",
            [b.0],
        )?;
        Ok(())
    })
    .await
    .unwrap();

    let rows = repo
        .to_compare(seeded.sources[0], vec!["a1".to_owned(), "other".to_owned()])
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.version, a);
    assert_eq!(row.track, track);
    assert_eq!(row.kind, StateKind::Liked);
    assert_eq!(row.app, StateField::Liked { on: false });
    assert_eq!(row.seen, StateField::Liked { on: true });
    assert_eq!(row.base, None);
    assert_eq!(row.base_at, None);
    assert!(!row.waiting);

    let rows = repo
        .to_compare(seeded.sources[1], vec!["b1".to_owned()])
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, StateKind::Rating);
    assert_eq!(rows[0].app, StateField::Rating { stars: None });
    assert_eq!(rows[0].seen, StateField::Rating { stars: Some(3) });
    assert_eq!(rows[0].base, Some(StateField::Rating { stars: Some(3) }));
    assert_eq!(rows[0].base_at, Some(10));
    assert!(!rows[0].waiting);

    let stars = StateField::Rating { stars: Some(5) };
    repo.set_state(
        vec![track],
        stars,
        vec![Outgoing {
            version: b,
            source: seeded.sources[1],
            item: "b1".to_owned(),
            field: stars,
        }],
        100,
    )
    .await
    .unwrap();
    let rows = repo
        .to_compare(seeded.sources[1], vec!["b1".to_owned()])
        .await
        .unwrap();
    assert_eq!(rows[0].app, stars);
    assert!(rows[0].waiting);
    let rows = outbox_rows(&db).await;
    assert_eq!(rows.len(), 1);
    let payload: Outgoing = serde_json::from_str(&rows[0].4).unwrap();
    assert_eq!(payload.field, stars);
    assert!(repo
        .to_compare(seeded.sources[0], vec!["missing".to_owned()])
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn bookmarks_are_listed_edited_and_removed() {
    let db = memory_db().await;
    let seeded = seed(
        &db,
        &["A"],
        vec![
            SeedTrack::new("One", 100_000, 0, "one"),
            SeedTrack::new("Two", 100_000, 0, "two"),
        ],
    )
    .await;
    let repo = StateRepo::new(db.clone());
    let first = repo
        .add_bookmark(
            seeded.tracks[0],
            1_000,
            Some(2_000),
            "Chorus".to_owned(),
            "the part".to_owned(),
            50,
        )
        .await
        .unwrap();
    let second = repo
        .add_bookmark(
            seeded.tracks[0],
            4_000,
            None,
            "Place".to_owned(),
            String::new(),
            60,
        )
        .await
        .unwrap();
    let other = repo
        .add_bookmark(
            seeded.tracks[1],
            500,
            Some(800),
            "Intro".to_owned(),
            String::new(),
            70,
        )
        .await
        .unwrap();
    let err = repo
        .add_bookmark(
            seeded.tracks[0],
            1_000,
            Some(1_000),
            "Bad".to_owned(),
            String::new(),
            0,
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidInput);
    let err = repo
        .add_bookmark(
            TrackId(999_999),
            0,
            None,
            "Gone".to_owned(),
            String::new(),
            0,
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);

    let list = repo.bookmarks(Some(seeded.tracks[0])).await.unwrap();
    assert_eq!(
        list.iter().map(|bookmark| bookmark.id).collect::<Vec<_>>(),
        vec![first, second]
    );
    assert_eq!(list[0].created_at, 50);
    assert_eq!(list[0].note, "the part");
    assert_eq!(list[1].end_ms, None);
    assert_eq!(repo.bookmarks(None).await.unwrap().len(), 3);

    repo.edit_bookmark(first, "Chorus 2".to_owned(), "new note".to_owned())
        .await
        .unwrap();
    let list = repo.bookmarks(Some(seeded.tracks[0])).await.unwrap();
    assert_eq!(list[0].label, "Chorus 2");
    assert_eq!(list[0].note, "new note");
    assert_eq!(
        repo.edit_bookmark(BookmarkId(999_999), "x".to_owned(), "y".to_owned())
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );

    repo.remove_bookmark(second).await.unwrap();
    assert_eq!(repo.bookmarks(Some(seeded.tracks[0])).await.unwrap().len(), 1);
    assert_eq!(
        repo.remove_bookmark(second).await.unwrap_err().code,
        ErrorCode::NotFound
    );
    let all = repo.bookmarks(None).await.unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|bookmark| bookmark.id == other));
}

#[tokio::test]
async fn stats_counts_ranges_and_tops() {
    let db = memory_db().await;
    let seeded = seed(
        &db,
        &["A"],
        vec![
            SeedTrack::new("Alpha", 200_000, 0, "alpha")
                .with_album("First")
                .with_artist("Ann"),
            SeedTrack::new("Beta", 300_000, 0, "beta")
                .with_album("Second")
                .with_artist("Bob"),
        ],
    )
    .await;
    let repo = StateRepo::new(db.clone());
    let alpha = seeded.tracks[0];
    let beta = seeded.tracks[1];
    let day = 20_000i64;
    let now = day * DAY_MS + 12 * HOUR_MS;
    let old = (day - 10) * DAY_MS + 12 * HOUR_MS;
    let record = |track: TrackId, started_at: i64, played_ms: u32| PlayRecord {
        track,
        source: Some(seeded.sources[0]),
        started_at,
        played_ms,
        completed: true,
        device: "pc".to_owned(),
    };
    repo.record_play(record(alpha, now - 3_000, 200_000)).await.unwrap();
    repo.record_play(record(alpha, now - 2_000, 200_000)).await.unwrap();
    repo.record_play(record(beta, now - 1_000, 300_000)).await.unwrap();
    repo.record_play(record(alpha, old, 200_000)).await.unwrap();

    let week = repo.stats(StatsRange::Week, now, |_| 0).await.unwrap();
    assert_eq!(week.plays, 3);
    assert_eq!(week.listened_ms, 700_000);
    assert_eq!(week.discovered, 1, "Alpha was first heard before this week");
    assert_eq!(week.streak_days, 1);
    assert_eq!(week.by_day.len(), 1);
    assert_eq!(week.by_day[0].day, 20241004);
    assert_eq!(week.by_day[0].listened_ms, 700_000);
    assert_eq!(week.by_hour[11], 700_000);
    assert_eq!(week.by_hour.iter().sum::<u64>(), 700_000);
    assert_eq!(week.top_tracks.len(), 2);
    assert_eq!(week.top_tracks[0].name, "Alpha");
    assert_eq!(week.top_tracks[0].plays, 2);
    assert_eq!(week.top_tracks[0].listened_ms, 400_000);
    assert_eq!(week.top_tracks[1].name, "Beta");
    assert_eq!(week.top_tracks[1].plays, 1);
    assert_eq!(week.top_artists.len(), 2);
    assert_eq!(week.top_artists[0].name, "Ann");
    assert_eq!(week.top_artists[0].plays, 2);
    assert_eq!(week.top_artists[1].name, "Bob");
    assert_eq!(week.top_albums.len(), 2);
    assert_eq!(week.top_albums[0].name, "First");
    assert_eq!(week.top_albums[0].plays, 2);
    assert_eq!(week.top_albums[1].name, "Second");

    let all = repo.stats(StatsRange::All, now, |_| 0).await.unwrap();
    assert_eq!(all.plays, 4);
    assert_eq!(all.listened_ms, 900_000);
    assert_eq!(all.discovered, 2);
    assert_eq!(all.top_tracks[0].plays, 3);
    assert_eq!(all.top_tracks[0].listened_ms, 600_000);
    assert_eq!(all.top_albums[0].plays, 3);
    assert_eq!(all.by_day.len(), 2);
    assert_eq!(all.by_day[0].day, 20240924);
    assert_eq!(all.by_day[0].listened_ms, 200_000);
    assert_eq!(all.by_day[1].day, 20241004);
    assert_eq!(all.by_day[1].listened_ms, 700_000);
}

#[tokio::test]
async fn settings_reject_bad_values() {
    let db = memory_db().await;
    let repo = SettingsRepo::new(db.clone());
    let autoplay = SettingKey::PlaybackAutoplay;
    assert_eq!(repo.get(autoplay.clone()).await.unwrap(), json!(false));
    repo.set(autoplay.clone(), json!(true)).await.unwrap();
    assert_eq!(repo.get(autoplay.clone()).await.unwrap(), json!(true));

    let err = repo.set(autoplay.clone(), json!("yes")).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidInput);
    assert_eq!(repo.get(autoplay.clone()).await.unwrap(), json!(true), "the old value stays");
    let raw: String = db
        .read(|conn| {
            conn.query_row(
                "SELECT value_json FROM settings WHERE key = 'playback.autoplay'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(raw, "true");

    db.write("test.corrupt", |tx| {
        tx.execute(
            "UPDATE settings SET value_json = 'not json' WHERE key = 'playback.autoplay'",
            [],
        )?;
        tx.execute(
            "INSERT INTO settings(key, value_json) VALUES ('cache.limit_bytes', '\"lots\"')",
            [],
        )?;
        tx.execute(
            "INSERT INTO settings(key, value_json) VALUES ('future.setting', '123')",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();

    assert_eq!(repo.get(autoplay.clone()).await.unwrap(), json!(false));
    let cache = SettingKey::CacheLimitBytes;
    assert_eq!(repo.get(cache.clone()).await.unwrap(), cache.default_value());
    let raw: String = db
        .read(|conn| {
            conn.query_row(
                "SELECT value_json FROM settings WHERE key = 'playback.autoplay'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(raw, "not json", "an unreadable stored value is not deleted");
    let unknown: String = db
        .read(|conn| {
            conn.query_row(
                "SELECT value_json FROM settings WHERE key = 'future.setting'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(unknown, "123");

    let default_autoplay = json!(false);
    let default_cache = cache.default_value();
    let all = repo.all().await.unwrap();
    assert_eq!(all.get(&autoplay), Some(&default_autoplay));
    assert_eq!(all.get(&cache), Some(&default_cache));
    assert!(!all.keys().any(|key| key.to_string() == "future.setting"));

    let ui = SettingKey::Ui("shortcuts".to_owned());
    let value = json!({ "play": "space" });
    repo.set(ui.clone(), value.clone()).await.unwrap();
    assert_eq!(repo.get(ui.clone()).await.unwrap(), value);
    let all = repo.all().await.unwrap();
    assert_eq!(all.get(&ui), Some(&value));
    let huge = json!("x".repeat(17 * 1024));
    assert_eq!(
        repo.set(ui.clone(), huge).await.unwrap_err().code,
        ErrorCode::InvalidInput
    );
    assert_eq!(repo.get(ui).await.unwrap(), value);
    assert_eq!(
        repo.set(SettingKey::Ui(String::new()), json!(null))
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );
    assert_eq!(
        repo.set(SettingKey::ThemeContrast, json!(101))
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );
}

#[tokio::test]
async fn presets_keep_one_active() {
    let db = memory_db().await;
    let repo = SettingsRepo::new(db.clone());
    let first_doc = HomeDoc {
        name: "First".to_owned(),
        ..HomeDoc::default()
    };
    let first = repo
        .save_preset(None, "First".to_owned(), first_doc.clone(), None, 100)
        .await
        .unwrap();
    let second_doc = HomeDoc {
        name: "Second".to_owned(),
        skin: SkinRef {
            id: "user.night".to_owned(),
            ..SkinRef::default()
        },
        ..HomeDoc::default()
    };
    let second = repo
        .save_preset(None, "Second".to_owned(), second_doc.clone(), None, 200)
        .await
        .unwrap();

    let presets = repo.presets().await.unwrap();
    assert_eq!(presets.len(), 2);
    assert_eq!(presets[0].id, first);
    assert_eq!(presets[0].name, "First");
    assert_eq!(presets[0].skin, "aurestia.signal");
    assert!(!presets[0].builtin);
    assert!(presets[0].active, "the first preset becomes active");
    assert_eq!(presets[1].id, second);
    assert_eq!(presets[1].skin, "user.night");
    assert!(!presets[1].active);

    repo.activate_preset(second).await.unwrap();
    let presets = repo.presets().await.unwrap();
    assert_eq!(presets.iter().filter(|preset| preset.active).count(), 1);
    assert!(!presets[0].active);
    assert!(presets[1].active);
    assert_eq!(repo.preset(second).await.unwrap(), second_doc);

    let updated = HomeDoc {
        name: "First B".to_owned(),
        skin: SkinRef {
            id: "user.signal".to_owned(),
            ..SkinRef::default()
        },
        ..first_doc.clone()
    };
    repo.save_preset(Some(first), "First B".to_owned(), updated.clone(), None, 300)
        .await
        .unwrap();
    let presets = repo.presets().await.unwrap();
    assert_eq!(presets[0].name, "First B");
    assert_eq!(presets[0].skin, "user.signal");
    assert!(!presets[0].active);
    assert!(presets[1].active);
    assert_eq!(repo.preset(first).await.unwrap(), updated);

    repo.delete_preset(second).await.unwrap();
    let presets = repo.presets().await.unwrap();
    assert_eq!(presets.len(), 1);
    assert!(presets[0].active, "one preset stays active");

    let builtin_doc = HomeDoc {
        name: "Signal".to_owned(),
        ..HomeDoc::default()
    };
    let builtin = repo
        .save_preset(
            None,
            "Signal".to_owned(),
            builtin_doc.clone(),
            Some("signal-lobby".to_owned()),
            400,
        )
        .await
        .unwrap();
    let presets = repo.presets().await.unwrap();
    let builtin_summary = presets
        .iter()
        .find(|preset| preset.id == builtin)
        .unwrap();
    assert!(builtin_summary.builtin);
    assert!(!builtin_summary.active, "an existing active preset stays");
    let again = repo
        .save_preset(
            None,
            "Signal".to_owned(),
            builtin_doc,
            Some("signal-lobby".to_owned()),
            500,
        )
        .await
        .unwrap();
    assert_eq!(again, builtin);
    assert_eq!(
        repo.presets()
            .await
            .unwrap()
            .iter()
            .filter(|preset| preset.builtin)
            .count(),
        1
    );

    repo.rename_preset(builtin, "Signal 2".to_owned()).await.unwrap();
    assert!(repo
        .presets()
        .await
        .unwrap()
        .iter()
        .any(|preset| preset.id == builtin && preset.name == "Signal 2"));
    assert_eq!(
        repo.activate_preset(PresetId(999_999)).await.unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(
        repo.preset(PresetId(999_999)).await.unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(
        repo.delete_preset(PresetId(999_999)).await.unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(
        repo.rename_preset(PresetId(999_999), "x".to_owned())
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(
        repo.save_preset(
            Some(PresetId(999_999)),
            "x".to_owned(),
            HomeDoc::default(),
            None,
            0
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn eq_and_device_profiles_are_remembered() {
    let db = memory_db().await;
    let repo = SettingsRepo::new(db.clone());
    let flat = EqCurve::flat();
    let user = repo
        .save_eq_profile(None, "User".to_owned(), EqOrigin::User, flat.clone())
        .await
        .unwrap();
    let bass = EqCurve {
        preamp_db: 2.0,
        ..flat.clone()
    };
    let imported = repo
        .save_eq_profile(None, "Bass".to_owned(), EqOrigin::Imported, bass.clone())
        .await
        .unwrap();
    assert_eq!(
        repo.save_eq_profile(None, "User".to_owned(), EqOrigin::User, flat.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );
    let profiles = repo.eq_profiles().await.unwrap();
    assert_eq!(
        profiles,
        vec![
            EqProfile {
                id: user,
                name: "User".to_owned(),
                origin: EqOrigin::User,
                curve: flat.clone(),
            },
            EqProfile {
                id: imported,
                name: "Bass".to_owned(),
                origin: EqOrigin::Imported,
                curve: bass,
            },
        ]
    );
    repo.save_eq_profile(
        Some(imported),
        "Bass 2".to_owned(),
        EqOrigin::Imported,
        flat.clone(),
    )
    .await
    .unwrap();
    let profiles = repo.eq_profiles().await.unwrap();
    assert_eq!(profiles[1].name, "Bass 2");
    assert_eq!(profiles[1].curve, flat);
    assert_eq!(
        repo.save_eq_profile(
            Some(EqProfileId(999_999)),
            "Nope".to_owned(),
            EqOrigin::User,
            flat.clone(),
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::NotFound
    );

    let profile = DeviceProfile {
        device: "headset".to_owned(),
        name: "Headset".to_owned(),
        eq: Some(user),
        gain_mode: Some(GainMode::Track),
        quality: Some(Quality::Kbps192),
        volume: Some(0.6),
    };
    repo.save_device_profile(profile.clone(), 100).await.unwrap();
    assert_eq!(repo.device_profiles().await.unwrap(), vec![profile.clone()]);
    let updated = DeviceProfile {
        name: "Headset Pro".to_owned(),
        ..profile.clone()
    };
    repo.save_device_profile(updated.clone(), 200).await.unwrap();
    assert_eq!(repo.device_profiles().await.unwrap(), vec![updated.clone()]);

    repo.delete_eq_profile(user).await.unwrap();
    let devices = repo.device_profiles().await.unwrap();
    assert_eq!(devices[0].eq, None, "deleting the EQ keeps the device profile");
    assert_eq!(devices[0].gain_mode, Some(GainMode::Track));
    assert_eq!(devices[0].quality, Some(Quality::Kbps192));
    assert_eq!(devices[0].volume, Some(0.6));
    assert_eq!(
        repo.delete_eq_profile(user).await.unwrap_err().code,
        ErrorCode::NotFound
    );
    let stale = DeviceProfile {
        eq: Some(user),
        ..updated
    };
    assert_eq!(
        repo.save_device_profile(stale, 300).await.unwrap_err().code,
        ErrorCode::NotFound
    );
    repo.delete_device_profile("headset".to_owned()).await.unwrap();
    assert!(repo.device_profiles().await.unwrap().is_empty());
    assert_eq!(
        repo.delete_device_profile("headset".to_owned())
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn widgets_and_their_data_are_remembered() {
    let db = memory_db().await;
    let repo = SettingsRepo::new(db.clone());
    let id = WidgetId("dev.example.clock".to_owned());
    let record = WidgetRecord {
        id: id.clone(),
        version: "1.0.0".to_owned(),
        manifest: json!({ "id": "dev.example.clock", "version": "1.0.0", "uses": ["playing"] }),
        path: "widgets/dev.example.clock/1.0.0".to_owned(),
        grants: vec![
            Permission::from("playing".to_owned()),
            Permission::from("storage".to_owned()),
        ],
        installed_at: 42,
    };
    repo.save_widget(record.clone()).await.unwrap();
    assert_eq!(repo.widgets().await.unwrap(), vec![record.clone()]);

    let grants = vec![Permission::from("do:library".to_owned())];
    repo.set_widget_grants(id.clone(), grants.clone()).await.unwrap();
    let widgets = repo.widgets().await.unwrap();
    assert_eq!(widgets[0].grants, grants);
    assert_eq!(widgets[0].manifest, record.manifest);

    repo.widget_kv_set(id.clone(), "count".to_owned(), "3".to_owned())
        .await
        .unwrap();
    assert_eq!(
        repo.widget_kv_get(id.clone(), "count".to_owned())
            .await
            .unwrap()
            .as_deref(),
        Some("3")
    );
    repo.widget_kv_set(id.clone(), "count".to_owned(), "4".to_owned())
        .await
        .unwrap();
    assert_eq!(
        repo.widget_kv_get(id.clone(), "count".to_owned())
            .await
            .unwrap()
            .as_deref(),
        Some("4")
    );
    repo.widget_kv_remove(id.clone(), "count".to_owned()).await.unwrap();
    assert_eq!(
        repo.widget_kv_get(id.clone(), "count".to_owned()).await.unwrap(),
        None
    );
    repo.widget_kv_set(id.clone(), "keep".to_owned(), "yes".to_owned())
        .await
        .unwrap();

    repo.remove_widget(id.clone()).await.unwrap();
    assert!(repo.widgets().await.unwrap().is_empty());
    assert_eq!(
        repo.widget_kv_get(id.clone(), "keep".to_owned()).await.unwrap(),
        None,
        "its data goes with it"
    );
    assert_eq!(
        repo.remove_widget(id.clone()).await.unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(
        repo.set_widget_grants(id, Vec::new()).await.unwrap_err().code,
        ErrorCode::NotFound
    );
    let missing = WidgetId("dev.example.missing".to_owned());
    assert_eq!(
        repo.widget_kv_set(missing, "k".to_owned(), "v".to_owned())
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
}

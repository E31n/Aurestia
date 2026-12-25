//! Ingesting what providers scan: batching, missing items, renames, cancellation, progress.

#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use au_contracts::engine::{TrackFilter, TrackSort};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs, VersionId};
use au_contracts::library::{LikeHook, Outgoing, StateField, UpsertStats};
use au_contracts::model::{AudioFormat, Availability, Codec, ReplayGain, Track};
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, RemoteTrack, ScanBatch, ScanSink, SourceConfig, SourceKind, StreamRequest,
    StreamSource, SyncCursor,
};
use au_contracts::rt::BoxFut;
use au_library::ingest::{CancelToken, Ingest, ScanProgress};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::playlists::{NewPlaylist, PlaylistRepo};
use au_store::sources::SourceRepo;
use au_store::state::StateRepo;
use au_testkit::{FakeLikes, FakeProvider, FakeRuntime, START, library};
use tokio::sync::{Notify, mpsc, watch};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

fn track(item: &str, title: &str, duration_ms: u32) -> RemoteTrack {
    RemoteTrack {
        item: item.to_owned(),
        title: title.to_owned(),
        artists: vec!["Artist".to_owned()],
        album: Some("Album".to_owned()),
        album_artist: Some("Artist".to_owned()),
        disc_no: Some(1),
        track_no: Some(1),
        year: Some(2020),
        genres: vec!["Rock".to_owned()],
        duration_ms,
        format: AudioFormat {
            codec: Codec::Flac,
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            bitrate_kbps: None,
        },
        size_bytes: Some(1024),
        path: Some(format!("/music/Album/{item}")),
        cover_key: None,
        mbid_recording: None,
        mbid_album: None,
        gain: ReplayGain::default(),
        liked: None,
        rating: None,
        play_count: None,
        last_played_at: None,
        added_at: Some(START),
        modified_at: Some(START),
        compilation: None,
    }
}

fn source_config() -> SourceConfig {
    SourceConfig {
        id: SourceId(0),
        kind: SourceKind::Local,
        name: "Test".into(),
        enabled: true,
        priority: 0,
        base_url: None,
        username: None,
        options: serde_json::json!({}),
    }
}

async fn fresh() -> (Db, Arc<FakeRuntime>, SourceId) {
    let rt = FakeRuntime::new();
    let db = Db::open(
        DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        },
        rt.clone(),
    )
    .await
    .unwrap();
    let source = SourceRepo::new(db.clone()).add(source_config(), START).await.unwrap();
    (db, rt, source)
}

async fn tracks(db: &Db) -> Vec<Track> {
    LibraryRepo::new(db.clone())
        .tracks(TrackFilter::All, TrackSort::default(), 0, 500)
        .await
        .unwrap()
        .items
}

async fn track_of(db: &Db, source: SourceId, item: &str) -> TrackId {
    tracks(db)
        .await
        .into_iter()
        .find(|track| {
            track
                .versions
                .iter()
                .any(|version| version.source == source && version.item == item)
        })
        .unwrap_or_else(|| panic!("no track holds item {item}"))
        .id
}

async fn version_of(db: &Db, source: SourceId, item: &str) -> VersionId {
    let track_id = track_of(db, source, item).await;
    LibraryRepo::new(db.clone())
        .track(track_id)
        .await
        .unwrap()
        .versions
        .into_iter()
        .find(|version| version.source == source && version.item == item)
        .unwrap()
        .id
}

async fn missing_versions(db: &Db) -> i64 {
    db.read(|conn| {
        conn.query_row(
            "SELECT count(*) FROM track_versions WHERE missing_since IS NOT NULL",
            (),
            |row| row.get::<_, i64>(0),
        )
    })
    .await
    .unwrap()
}

async fn total_changes(db: &Db) -> u64 {
    db.read(|conn| Ok(conn.total_changes())).await.unwrap()
}

async fn known_count(db: &Db, source: SourceId) -> usize {
    LibraryRepo::new(db.clone()).known(source).await.unwrap().len()
}

async fn cursor(db: &Db, source: SourceId) -> Option<SyncCursor> {
    SourceRepo::new(db.clone()).cursor(source).await.unwrap()
}

struct Plan {
    since: Option<SyncCursor>,
    steps: Vec<Step>,
    result: Result<SyncCursor, CoreError>,
}

enum Step {
    Batch(ScanBatch),
    Unchanged(Vec<String>),
    Cancel,
    Refused(ScanBatch),
    /// The sink knows one item; whether with its size and date.
    Knows {
        stamped: bool,
    },
}

struct ScriptProvider {
    source: SourceId,
    plans: Mutex<VecDeque<Plan>>,
    cancel: Option<CancelToken>,
}

impl ScriptProvider {
    fn new(source: SourceId, plans: Vec<Plan>, cancel: Option<CancelToken>) -> Self {
        Self {
            source,
            plans: Mutex::new(plans.into()),
            cancel,
        }
    }
}

impl MediaProvider for ScriptProvider {
    fn source(&self) -> SourceId {
        self.source
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::INDEXABLE
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(async { Err::<Health, CoreError>(CoreError::new(ErrorCode::Unsupported, "no health")) })
    }

    fn scan<'a>(
        &'a self,
        since: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async move {
            let plan = self
                .plans
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| CoreError::new(ErrorCode::Internal, "no scan plan left"))?;
            if plan.since != since {
                return Err(CoreError::new(ErrorCode::InvalidInput, "unexpected scan cursor"));
            }
            let Plan { steps, result, .. } = plan;
            for step in steps {
                match step {
                    Step::Batch(batch) => {
                        if sink.cancelled() {
                            return Err(CoreError::new(ErrorCode::Cancelled, "scan cancelled"));
                        }
                        sink.batch(batch).await?;
                    }
                    Step::Unchanged(items) => {
                        if sink.cancelled() {
                            return Err(CoreError::new(ErrorCode::Cancelled, "scan cancelled"));
                        }
                        sink.unchanged(items).await?;
                    }
                    Step::Cancel => {
                        if let Some(cancel) = &self.cancel {
                            cancel.cancel();
                        }
                    }
                    Step::Knows { stamped } => {
                        let known = sink.known().await?;
                        assert_eq!(known.len(), 1);
                        assert!(known.values().all(|stamp| stamp.size_bytes.is_some() == stamped));
                        assert!(known.values().all(|stamp| stamp.modified_at.is_some() == stamped));
                    }
                    Step::Refused(batch) => match sink.batch(batch).await {
                        Ok(()) => panic!("the sink accepted a batch after cancel"),
                        Err(error) => assert_eq!(error.code, ErrorCode::Cancelled),
                    },
                }
            }
            result
        })
    }

    fn resolve<'a>(&'a self, _: &'a str, _: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(async { Err::<StreamSource, CoreError>(CoreError::new(ErrorCode::Unsupported, "no stream")) })
    }
}

#[tokio::test]
async fn full_scan_reads_every_file_again() {
    let (db, rt, source) = fresh().await;
    let batch = |title: &str| {
        Step::Batch(ScanBatch {
            upserts: vec![track("one.flac", title, 100_000)],
            ..ScanBatch::default()
        })
    };
    let plan = |since: Option<SyncCursor>, steps: Vec<Step>| Plan {
        since,
        steps,
        result: Ok(SyncCursor(String::new())),
    };
    let provider = ScriptProvider::new(
        source,
        vec![
            plan(None, vec![batch("Old name")]),
            plan(
                Some(SyncCursor(String::new())),
                vec![
                    Step::Knows { stamped: true },
                    Step::Unchanged(vec!["one.flac".to_owned()]),
                ],
            ),
            plan(None, vec![Step::Knows { stamped: false }, batch("New name")]),
        ],
        None,
    );
    let ingest = Ingest::new(db.clone(), rt, None, None);
    for full in [true, false, true] {
        let (tx, _rx) = watch::channel(ScanProgress::default());
        ingest.run(&provider, full, tx, CancelToken::new()).await.unwrap();
    }
    let titles: Vec<String> = tracks(&db).await.into_iter().map(|track| track.title).collect();
    assert_eq!(titles, ["New name"]);
}

#[tokio::test]
async fn second_scan_changes_nothing() {
    let (db, rt, source) = fresh().await;
    let input: Vec<RemoteTrack> = (0..8)
        .map(|index| {
            track(
                &format!("item-{index}.flac"),
                &format!("Song {index}"),
                100_000 + index * 1000,
            )
        })
        .collect();
    let provider = FakeProvider::with(input).id(source);
    let ingest = Ingest::new(db.clone(), rt, None, None);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let first = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert_eq!(
        first.stats,
        UpsertStats {
            new_tracks: 8,
            new_versions: 8,
            updated: 0,
            unchanged: 0,
        }
    );
    assert_eq!(first.missing, 0);
    assert!(first.cursor_saved);
    let before_tracks = tracks(&db).await;
    assert_eq!(before_tracks.len(), 8);
    let before_known = LibraryRepo::new(db.clone()).known(source).await.unwrap();
    let before_counts = LibraryRepo::new(db.clone()).counts().await.unwrap();
    let before_changes = total_changes(&db).await;

    let (tx, _rx) = watch::channel(ScanProgress::default());
    let second = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert_eq!(
        second.stats,
        UpsertStats {
            new_tracks: 0,
            new_versions: 0,
            updated: 0,
            unchanged: 8,
        }
    );
    assert_eq!(second.missing, 0);
    assert!(second.cursor_saved);
    assert_eq!(
        total_changes(&db).await - before_changes,
        1,
        "only the source row is written on a rescan"
    );
    assert_eq!(tracks(&db).await, before_tracks);
    assert_eq!(LibraryRepo::new(db.clone()).known(source).await.unwrap(), before_known);
    assert_eq!(LibraryRepo::new(db.clone()).counts().await.unwrap(), before_counts);

    let (tx, _rx) = watch::channel(ScanProgress::default());
    let delta = ingest.run(&provider, false, tx, CancelToken::new()).await.unwrap();
    assert_eq!(delta.stats, UpsertStats::default());
    assert_eq!(delta.missing, 0);
    assert!(delta.cursor_saved);
    assert_eq!(total_changes(&db).await - before_changes, 2);
}

#[tokio::test]
async fn failed_scan_removes_nothing() {
    let (db, rt, source) = fresh().await;
    let input: Vec<RemoteTrack> = (0..4)
        .map(|index| {
            track(
                &format!("keep-{index}.flac"),
                &format!("Keep {index}"),
                120_000 + index * 1000,
            )
        })
        .collect();
    let provider = ScriptProvider::new(
        source,
        vec![
            Plan {
                since: None,
                steps: vec![
                    Step::Batch(ScanBatch {
                        upserts: input[..2].to_vec(),
                        removed: Vec::new(),
                        done: 2,
                        total: Some(4),
                    }),
                    Step::Batch(ScanBatch {
                        upserts: input[2..].to_vec(),
                        removed: Vec::new(),
                        done: 4,
                        total: Some(4),
                    }),
                ],
                result: Ok(SyncCursor("v1".into())),
            },
            Plan {
                since: None,
                steps: vec![Step::Batch(ScanBatch {
                    upserts: input[..2].to_vec(),
                    removed: vec!["keep-3.flac".into()],
                    done: 2,
                    total: Some(4),
                })],
                result: Err(CoreError::new(ErrorCode::Internal, "provider died")),
            },
            Plan {
                since: Some(SyncCursor("v1".into())),
                steps: vec![Step::Batch(ScanBatch {
                    upserts: Vec::new(),
                    removed: vec!["keep-0.flac".into()],
                    done: 1,
                    total: Some(1),
                })],
                result: Err(CoreError::new(ErrorCode::Internal, "provider died")),
            },
        ],
        None,
    );
    let ingest = Ingest::new(db.clone(), rt, None, None);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let first = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert_eq!(first.stats.new_tracks, 4);
    assert_eq!(cursor(&db, source).await, Some(SyncCursor("v1".into())));

    let (tx, _rx) = watch::channel(ScanProgress::default());
    let failed_full = ingest.run(&provider, true, tx, CancelToken::new()).await;
    assert_eq!(failed_full.unwrap_err().code, ErrorCode::Internal);
    assert_eq!(known_count(&db, source).await, 4);
    assert_eq!(
        missing_versions(&db).await,
        0,
        "a failed full scan marks nothing missing"
    );
    assert_eq!(cursor(&db, source).await, Some(SyncCursor("v1".into())));

    let (tx, _rx) = watch::channel(ScanProgress::default());
    let failed_delta = ingest.run(&provider, false, tx, CancelToken::new()).await;
    assert_eq!(failed_delta.unwrap_err().code, ErrorCode::Internal);
    assert_eq!(known_count(&db, source).await, 4);
    assert_eq!(missing_versions(&db).await, 0, "a failed delta scan drops its removals");
    assert_eq!(cursor(&db, source).await, Some(SyncCursor("v1".into())));
}

struct PausingProvider {
    source: SourceId,
    first: Vec<RemoteTrack>,
    rest: Vec<RemoteTrack>,
    cursor: SyncCursor,
    paused: Notify,
    resume: Notify,
}

impl MediaProvider for PausingProvider {
    fn source(&self) -> SourceId {
        self.source
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::INDEXABLE
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(async { Err::<Health, CoreError>(CoreError::new(ErrorCode::Unsupported, "no health")) })
    }

    fn scan<'a>(
        &'a self,
        since: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async move {
            assert!(since.is_none(), "the paused scan is a full scan");
            let total = u32::try_from(self.first.len() + self.rest.len()).unwrap_or(u32::MAX);
            let first_done = u32::try_from(self.first.len()).unwrap_or(u32::MAX);
            sink.batch(ScanBatch {
                upserts: self.first.clone(),
                removed: Vec::new(),
                done: first_done,
                total: Some(total),
            })
            .await?;
            self.paused.notify_one();
            self.resume.notified().await;
            if !self.rest.is_empty() {
                let done = u32::try_from(self.first.len() + self.rest.len()).unwrap_or(u32::MAX);
                sink.batch(ScanBatch {
                    upserts: self.rest.clone(),
                    removed: Vec::new(),
                    done,
                    total: Some(total),
                })
                .await?;
            }
            Ok(self.cursor.clone())
        })
    }

    fn resolve<'a>(&'a self, _: &'a str, _: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(async { Err::<StreamSource, CoreError>(CoreError::new(ErrorCode::Unsupported, "no stream")) })
    }
}

/// A provider that reads folder by folder can say that a song is gone from one before it finds it in the next.
#[tokio::test]
async fn gone_and_seen_again_is_there() {
    let (db, rt, source) = fresh().await;
    let batch = |upserts: Vec<RemoteTrack>, removed: &[&str]| {
        Step::Batch(ScanBatch {
            upserts,
            removed: removed.iter().map(|&item| item.to_owned()).collect(),
            done: 0,
            total: None,
        })
    };
    let songs = || {
        ["a", "b", "c"]
            .map(|item| track(item, &format!("Song {item}"), 100_000))
            .to_vec()
    };
    let provider = ScriptProvider::new(
        source,
        vec![
            Plan {
                since: None,
                steps: vec![batch(songs(), &[])],
                result: Ok(SyncCursor("v1".into())),
            },
            Plan {
                since: Some(SyncCursor("v1".into())),
                steps: vec![
                    batch(Vec::new(), &["a", "b", "c"]),
                    batch(vec![track("a", "Song a", 100_000)], &[]),
                    Step::Unchanged(vec!["b".into()]),
                ],
                result: Ok(SyncCursor("v2".into())),
            },
        ],
        None,
    );
    let ingest = Ingest::new(db.clone(), rt, None, None);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let delta = ingest.run(&provider, false, tx, CancelToken::new()).await.unwrap();
    assert_eq!(delta.missing, 1, "only c is gone");
    assert_eq!(missing_versions(&db).await, 1);
}

#[tokio::test]
async fn renamed_file_keeps_likes() {
    for (old_no, new_no) in [(None, None), (Some(4), Some(4))] {
        let (db, rt, source) = fresh().await;
        let mut old = track("old.flac", "Song", 180_000);
        old.track_no = old_no;
        old.path = Some("/music/Album/Old.flac".into());
        let filler_one = track("f1.flac", "Filler One", 90_000);
        let filler_two = track("f2.flac", "Filler Two", 110_000);
        let initial = FakeProvider::with(vec![old.clone(), filler_one.clone(), filler_two.clone()]).id(source);
        let ingest = Ingest::new(db.clone(), rt.clone(), None, None);
        let (tx, _rx) = watch::channel(ScanProgress::default());
        let first = ingest.run(&initial, true, tx, CancelToken::new()).await.unwrap();
        assert_eq!(first.missing, 0);

        let old_id = track_of(&db, source, "old.flac").await;
        StateRepo::new(db.clone())
            .set_state(vec![old_id], StateField::Rating { stars: Some(4) }, Vec::new(), START)
            .await
            .unwrap();
        let playlists = PlaylistRepo::new(db.clone());
        let playlist = playlists.create(NewPlaylist::manual("Favorites"), START).await.unwrap();
        playlists.insert_at(playlist, 0, old_id, START).await.unwrap();

        let mut new = track("new.flac", "Song", 180_000);
        new.track_no = new_no;
        new.path = Some("/music/Album/New.flac".into());
        new.added_at = None;
        let provider = PausingProvider {
            source,
            first: vec![new],
            rest: vec![filler_one, filler_two],
            cursor: SyncCursor("renamed".into()),
            paused: Notify::new(),
            resume: Notify::new(),
        };
        let driver_db = db.clone();
        let driver = async {
            provider.paused.notified().await;
            let new_id = track_of(&driver_db, source, "new.flac").await;
            if old_no.is_none() {
                assert_ne!(
                    new_id, old_id,
                    "the new path starts its own track while the old item is still known"
                );
            } else {
                assert_eq!(new_id, old_id, "the same number stays on the old track");
            }
            StateRepo::new(driver_db.clone())
                .set_state(vec![new_id], StateField::Liked { on: true }, Vec::new(), START)
                .await
                .unwrap();
            provider.resume.notify_one();
        };
        let (tx, _rx) = watch::channel(ScanProgress::default());
        let (outcome, ()) = tokio::join!(ingest.run(&provider, true, tx, CancelToken::new()), driver);
        let outcome = outcome.unwrap();
        assert_eq!(outcome.missing, 1, "the old path is missing");
        assert!(outcome.cursor_saved);
        assert_eq!(track_of(&db, source, "new.flac").await, old_id);
        assert_eq!(track_of(&db, source, "old.flac").await, old_id);
        assert_eq!(tracks(&db).await.len(), 3, "old and new are one track");
        let track = LibraryRepo::new(db.clone()).track(old_id).await.unwrap();
        assert!(track.state.liked, "a like on the new name in between stays");
        assert_eq!(track.state.rating, Some(4), "state of the old name stays");
        let items = playlists.all_items(playlist).await.unwrap();
        assert_eq!(items.len(), 1, "the playlist keeps one entry");
        assert_eq!(items[0].track, old_id, "the playlist keeps the old track");
        let versions: BTreeSet<&str> = track.versions.iter().map(|version| version.item.as_str()).collect();
        assert_eq!(versions.len(), 2);
        assert!(versions.contains("old.flac"));
        assert!(versions.contains("new.flac"));
        assert_eq!(
            track
                .versions
                .iter()
                .find(|version| version.item == "new.flac")
                .unwrap()
                .availability,
            Availability::Local
        );
        assert_eq!(
            track
                .versions
                .iter()
                .find(|version| version.item == "old.flac")
                .unwrap()
                .availability,
            Availability::Missing
        );
    }
}

#[tokio::test]
async fn manual_split_survives_rescan() {
    let (db, rt, source) = fresh().await;
    let first = track("a1.flac", "Same Song", 200_000);
    let second = track("a2.flac", "Same Song", 200_000);
    let provider = FakeProvider::with(vec![first, second]).id(source);
    let ingest = Ingest::new(db.clone(), rt, None, None);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let outcome = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert_eq!(outcome.stats.new_tracks, 1, "both files start on one track");
    assert_eq!(outcome.stats.new_versions, 2);
    let track_id = track_of(&db, source, "a1.flac").await;
    assert_eq!(track_of(&db, source, "a2.flac").await, track_id);
    let version = version_of(&db, source, "a2.flac").await;
    let split = LibraryRepo::new(db.clone()).split(version).await.unwrap();
    assert_ne!(split, track_id);
    assert_eq!(track_of(&db, source, "a2.flac").await, split);
    assert_eq!(track_of(&db, source, "a1.flac").await, track_id);

    let (tx, _rx) = watch::channel(ScanProgress::default());
    let outcome = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert_eq!(outcome.missing, 0);
    assert_eq!(track_of(&db, source, "a2.flac").await, split, "the manual split stays");
    assert_eq!(track_of(&db, source, "a1.flac").await, track_id);
    assert_eq!(tracks(&db).await.len(), 2);
}

#[tokio::test]
async fn manual_merge_survives_rescan() {
    let (db, rt, source) = fresh().await;
    let first = track("m1.flac", "First Song", 150_000);
    let second = track("m2.flac", "Second Song", 160_000);
    let provider = FakeProvider::with(vec![first, second]).id(source);
    let ingest = Ingest::new(db.clone(), rt, None, None);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let outcome = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert_eq!(outcome.stats.new_tracks, 2);
    let keep = track_of(&db, source, "m1.flac").await;
    let merge = track_of(&db, source, "m2.flac").await;
    assert_ne!(keep, merge);
    LibraryRepo::new(db.clone()).join(keep, merge).await.unwrap();
    assert_eq!(track_of(&db, source, "m2.flac").await, keep);
    assert_eq!(tracks(&db).await.len(), 1);

    let (tx, _rx) = watch::channel(ScanProgress::default());
    let outcome = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert_eq!(outcome.missing, 0);
    assert_eq!(track_of(&db, source, "m1.flac").await, keep);
    assert_eq!(track_of(&db, source, "m2.flac").await, keep, "the manual merge stays");
    assert_eq!(tracks(&db).await.len(), 1);
}

#[tokio::test]
async fn cancel_stops_within_one_batch() {
    let (db, rt, source) = fresh().await;
    let old_one = track("old-one.flac", "Old One", 100_000);
    let old_two = track("old-two.flac", "Old Two", 110_000);
    let new_one = track("new-one.flac", "New One", 120_000);
    let new_two = track("new-two.flac", "New Two", 130_000);
    let token = CancelToken::new();
    let provider = ScriptProvider::new(
        source,
        vec![
            Plan {
                since: None,
                steps: vec![Step::Batch(ScanBatch {
                    upserts: vec![old_one, old_two],
                    removed: Vec::new(),
                    done: 2,
                    total: Some(2),
                })],
                result: Ok(SyncCursor("v1".into())),
            },
            Plan {
                since: Some(SyncCursor("v1".into())),
                steps: vec![
                    Step::Batch(ScanBatch {
                        upserts: vec![new_one],
                        removed: vec!["old-one.flac".into(), "old-two.flac".into()],
                        done: 1,
                        total: Some(2),
                    }),
                    Step::Cancel,
                    Step::Refused(ScanBatch {
                        upserts: vec![new_two],
                        removed: Vec::new(),
                        done: 2,
                        total: Some(2),
                    }),
                ],
                result: Ok(SyncCursor("v2".into())),
            },
        ],
        Some(token.clone()),
    );
    let likes = FakeLikes::new();
    let hook: Arc<dyn LikeHook> = likes.clone();
    let ingest = Ingest::new(db.clone(), rt, None, Some(hook));
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let first = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert!(first.cursor_saved);
    assert_eq!(cursor(&db, source).await, Some(SyncCursor("v1".into())));
    let calls_before = likes.calls().len();

    let (tx, rx) = watch::channel(ScanProgress::default());
    let result = ingest.run(&provider, false, tx, token).await;
    assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
    assert_eq!(
        cursor(&db, source).await,
        Some(SyncCursor("v1".into())),
        "the old cursor stays"
    );
    assert_eq!(known_count(&db, source).await, 3, "new-one is stored, new-two is not");
    assert_eq!(missing_versions(&db).await, 0, "removals are not applied");
    assert_eq!(
        likes.calls().len(),
        calls_before,
        "the like hook is not asked after cancel"
    );
    assert_eq!(rx.borrow().done, 1);
    assert_eq!(rx.borrow().total, Some(2));
}

#[tokio::test]
async fn back_again_is_not_missing() {
    let (db, rt, source) = fresh().await;
    let a = track("a.flac", "Alpha", 100_000);
    let b = track("b.flac", "Beta", 100_000);
    let provider = ScriptProvider::new(
        source,
        vec![
            Plan {
                since: None,
                steps: vec![Step::Batch(ScanBatch {
                    upserts: vec![a, b],
                    removed: Vec::new(),
                    done: 2,
                    total: Some(2),
                })],
                result: Ok(SyncCursor("v1".into())),
            },
            Plan {
                since: None,
                steps: Vec::new(),
                result: Ok(SyncCursor("v2".into())),
            },
            Plan {
                since: None,
                steps: vec![Step::Unchanged(vec!["a.flac".into(), "b.flac".into()])],
                result: Ok(SyncCursor("v3".into())),
            },
        ],
        None,
    );
    let ingest = Ingest::new(db.clone(), rt.clone(), None, None);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let first = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert_eq!(first.missing, 0);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let unplugged = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert_eq!(unplugged.missing, 2);
    assert_eq!(missing_versions(&db).await, 2);
    assert!(
        tracks(&db)
            .await
            .iter()
            .all(|track| track.versions.iter().all(|v| v.availability == Availability::Missing))
    );
    rt.advance_ms(40 * DAY_MS);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let back = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert_eq!(back.missing, 0);
    assert_eq!(missing_versions(&db).await, 0);
    let after = tracks(&db).await;
    assert_eq!(after.len(), 2);
    for track in after {
        assert!(!track.versions.is_empty());
        for version in track.versions {
            assert_eq!(version.availability, Availability::Local);
        }
    }
    assert_eq!(cursor(&db, source).await, Some(SyncCursor("v3".into())));

    // The track of a returning item now belongs to another song.
    let (db, rt, source) = fresh().await;
    let mut a = track("a1", "Old", 90_000);
    a.album = Some("Album A".into());
    a.path = Some("/music/Album A/a1.flac".into());
    a.mbid_recording = Some("id-a".into());
    let mut b_old = track("b1", "Old", 90_000);
    b_old.album = Some("Album B".into());
    b_old.path = Some("/music/Album B/b1.flac".into());
    b_old.mbid_recording = Some("id-b".into());
    let mut b_new = b_old.clone();
    b_new.title = "New".into();
    let provider = ScriptProvider::new(
        source,
        vec![
            Plan {
                since: None,
                steps: vec![Step::Batch(ScanBatch {
                    upserts: vec![a, b_old.clone()],
                    removed: Vec::new(),
                    done: 2,
                    total: Some(2),
                })],
                result: Ok(SyncCursor("w1".into())),
            },
            Plan {
                since: None,
                steps: vec![Step::Batch(ScanBatch {
                    upserts: vec![b_old],
                    removed: Vec::new(),
                    done: 1,
                    total: Some(1),
                })],
                result: Ok(SyncCursor("w2".into())),
            },
            Plan {
                since: None,
                steps: vec![Step::Batch(ScanBatch {
                    upserts: vec![b_new.clone()],
                    removed: Vec::new(),
                    done: 1,
                    total: Some(1),
                })],
                result: Ok(SyncCursor("w3".into())),
            },
            Plan {
                since: None,
                steps: vec![
                    Step::Unchanged(vec!["a1".into()]),
                    Step::Batch(ScanBatch {
                        upserts: vec![b_new],
                        removed: Vec::new(),
                        done: 1,
                        total: Some(1),
                    }),
                ],
                result: Ok(SyncCursor("w4".into())),
            },
        ],
        None,
    );
    let ingest = Ingest::new(db.clone(), rt.clone(), None, None);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    let old_track = track_of(&db, source, "a1").await;
    assert_eq!(
        track_of(&db, source, "b1").await,
        old_track,
        "two versions share the song"
    );
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let unplugged = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert_eq!(unplugged.missing, 1);
    assert_eq!(track_of(&db, source, "a1").await, old_track);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    let changed = LibraryRepo::new(db.clone()).track(old_track).await.unwrap();
    assert_eq!(changed.title, "New", "the other item now names the song");
    rt.advance_ms(40 * DAY_MS);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let back = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert_eq!(back.missing, 0);
    assert_eq!(missing_versions(&db).await, 0);
    let a_after = track_of(&db, source, "a1").await;
    let b_after = track_of(&db, source, "b1").await;
    assert_eq!(b_after, old_track);
    assert_ne!(a_after, old_track, "the returning item gets a track of its own");
    let a_track = LibraryRepo::new(db.clone()).track(a_after).await.unwrap();
    assert_eq!(a_track.title, "Old");
    assert_eq!(a_track.versions.len(), 1);
    assert_eq!(a_track.versions[0].availability, Availability::Local);
    let b_track = LibraryRepo::new(db.clone()).track(b_after).await.unwrap();
    assert_eq!(b_track.title, "New");
    assert_eq!(b_track.versions.len(), 1);
    assert_eq!(tracks(&db).await.len(), 2);
    assert_eq!(known_count(&db, source).await, 2);
}

#[derive(Clone, Copy)]
enum HookReply {
    Yes,
    No,
    Fail,
}

struct TestLikes {
    reply: Mutex<HookReply>,
    calls: Mutex<Vec<(SourceId, Vec<String>, UnixMs)>>,
}

impl TestLikes {
    fn new(reply: HookReply) -> Arc<Self> {
        Arc::new(Self {
            reply: Mutex::new(reply),
            calls: Mutex::new(Vec::new()),
        })
    }

    fn set(&self, reply: HookReply) {
        *self.reply.lock().unwrap() = reply;
    }

    fn calls(&self) -> Vec<(SourceId, Vec<String>, UnixMs)> {
        self.calls.lock().unwrap().clone()
    }
}

impl LikeHook for TestLikes {
    fn outgoing(&self, _: TrackId, _: StateField) -> BoxFut<'_, Result<Vec<Outgoing>, CoreError>> {
        Box::pin(async {
            let _ = self;
            Ok::<Vec<Outgoing>, CoreError>(Vec::new())
        })
    }

    fn scanned(&self, source: SourceId, items: Vec<String>, began_at: UnixMs) -> BoxFut<'_, Result<bool, CoreError>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push((source, items, began_at));
            match *self.reply.lock().unwrap() {
                HookReply::Yes => Ok(true),
                HookReply::No => Ok(false),
                HookReply::Fail => Err(CoreError::new(ErrorCode::Internal, "like check failed")),
            }
        })
    }
}

#[tokio::test]
async fn cursor_waits_for_likes() {
    let (db, rt, source) = fresh().await;
    let a = track("a.flac", "A Song", 100_000);
    let b = track("b.flac", "B Song", 110_000);
    let c = track("c.flac", "C Song", 120_000);
    let provider = ScriptProvider::new(
        source,
        vec![
            Plan {
                since: None,
                steps: vec![Step::Batch(ScanBatch {
                    upserts: vec![a, b],
                    removed: Vec::new(),
                    done: 2,
                    total: Some(2),
                })],
                result: Ok(SyncCursor("v1".into())),
            },
            Plan {
                since: Some(SyncCursor("v1".into())),
                steps: vec![
                    Step::Unchanged(vec!["b.flac".into()]),
                    Step::Batch(ScanBatch {
                        upserts: vec![c.clone()],
                        removed: vec!["a.flac".into()],
                        done: 1,
                        total: Some(1),
                    }),
                ],
                result: Ok(SyncCursor("v2".into())),
            },
            Plan {
                since: Some(SyncCursor("v1".into())),
                steps: vec![Step::Batch(ScanBatch {
                    upserts: vec![c],
                    removed: Vec::new(),
                    done: 1,
                    total: Some(1),
                })],
                result: Ok(SyncCursor("v3".into())),
            },
        ],
        None,
    );
    let hook = TestLikes::new(HookReply::Yes);
    let hook_dyn: Arc<dyn LikeHook> = hook.clone();
    let ingest = Ingest::new(db.clone(), rt.clone(), None, Some(hook_dyn));
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let first = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert!(first.cursor_saved);
    assert_eq!(cursor(&db, source).await, Some(SyncCursor("v1".into())));
    let calls = hook.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0],
        (source, vec!["a.flac".to_owned(), "b.flac".to_owned()], START)
    );

    hook.set(HookReply::No);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let second = ingest.run(&provider, false, tx, CancelToken::new()).await.unwrap();
    assert!(!second.cursor_saved, "the hook said no");
    assert_eq!(second.missing, 1);
    assert_eq!(cursor(&db, source).await, Some(SyncCursor("v1".into())));
    let calls = hook.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1], (source, vec!["c.flac".to_owned()], START));

    rt.advance_ms(1_000);
    hook.set(HookReply::Fail);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let third = ingest.run(&provider, false, tx, CancelToken::new()).await.unwrap();
    assert!(!third.cursor_saved, "a hook error keeps the cursor too");
    assert_eq!(third.missing, 0);
    assert_eq!(cursor(&db, source).await, Some(SyncCursor("v1".into())));
    let calls = hook.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[2], (source, vec!["c.flac".to_owned()], START + 1_000));
}

struct WaitingProvider {
    source: SourceId,
    batches: Vec<Vec<RemoteTrack>>,
    db: Db,
    started: mpsc::UnboundedSender<usize>,
    in_flight: Arc<AtomicUsize>,
    max_in_flight: Arc<AtomicUsize>,
    old_cursor: SyncCursor,
    new_cursor: SyncCursor,
}

impl MediaProvider for WaitingProvider {
    fn source(&self) -> SourceId {
        self.source
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::INDEXABLE
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(async { Err::<Health, CoreError>(CoreError::new(ErrorCode::Unsupported, "no health")) })
    }

    fn scan<'a>(
        &'a self,
        since: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async move {
            assert_eq!(since, Some(self.old_cursor.clone()));
            let total = u32::try_from(self.batches.iter().map(Vec::len).sum::<usize>()).unwrap_or(u32::MAX);
            let mut done = 0u32;
            for (index, batch_tracks) in self.batches.iter().enumerate() {
                done = done.saturating_add(u32::try_from(batch_tracks.len()).unwrap_or(u32::MAX));
                let batch = ScanBatch {
                    upserts: batch_tracks.clone(),
                    removed: Vec::new(),
                    done,
                    total: Some(total),
                };
                self.started.send(index).unwrap();
                let current = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                let _ = self.max_in_flight.fetch_max(current, Ordering::SeqCst);
                let result = sink.batch(batch).await;
                self.in_flight.fetch_sub(1, Ordering::SeqCst);
                result?;
                let pattern = format!("fast-{index}-%");
                let expected = i64::try_from(batch_tracks.len()).unwrap_or(i64::MAX);
                let stored: i64 = self
                    .db
                    .read(move |conn| {
                        conn.query_row(
                            "SELECT count(*) FROM track_versions WHERE item LIKE ?1",
                            [pattern.as_str()],
                            |row| row.get::<_, i64>(0),
                        )
                    })
                    .await?;
                assert_eq!(stored, expected, "batch {index} is stored before it returns");
                let cursor = SourceRepo::new(self.db.clone()).cursor(self.source).await?;
                assert_eq!(cursor, Some(self.old_cursor.clone()), "the cursor is saved early");
            }
            Ok(self.new_cursor.clone())
        })
    }

    fn resolve<'a>(&'a self, _: &'a str, _: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(async { Err::<StreamSource, CoreError>(CoreError::new(ErrorCode::Unsupported, "no stream")) })
    }
}

#[tokio::test]
async fn a_fast_source_waits() {
    let dir = tempfile::tempdir().unwrap();
    let rt = FakeRuntime::new();
    let db = Db::open(
        DbConfig {
            location: DbLocation::File(dir.path().join("library.db")),
            readers: 2,
        },
        rt.clone(),
    )
    .await
    .unwrap();
    let source = SourceRepo::new(db.clone()).add(source_config(), START).await.unwrap();
    SourceRepo::new(db.clone())
        .scanned(source, Some(SyncCursor("old".into())), 0)
        .await
        .unwrap();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let slow = db.write::<()>("test-slow", move |_tx| {
        let _ = release_rx.recv();
        Ok(())
    });
    let batches: Vec<Vec<RemoteTrack>> = (0..3u32)
        .map(|batch| {
            (0..2u32)
                .map(|index| {
                    track(
                        &format!("fast-{batch}-{index}"),
                        &format!("Fast {batch} {index}"),
                        120_000 + batch * 1000 + index,
                    )
                })
                .collect()
        })
        .collect();
    let (started_tx, mut started_rx) = mpsc::unbounded_channel();
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let provider = WaitingProvider {
        source,
        batches,
        db: db.clone(),
        started: started_tx,
        in_flight: in_flight.clone(),
        max_in_flight: max_in_flight.clone(),
        old_cursor: SyncCursor("old".into()),
        new_cursor: SyncCursor("new".into()),
    };
    let ingest = Ingest::new(db.clone(), rt, None, None);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let driver_db = db.clone();
    let driver = async move {
        assert_eq!(started_rx.recv().await, Some(0));
        assert!(
            started_rx.try_recv().is_err(),
            "the provider did not wait for the database"
        );
        let current = SourceRepo::new(driver_db.clone()).cursor(source).await.unwrap();
        assert_eq!(current, Some(SyncCursor("old".into())));
        let stored: i64 = driver_db
            .read(|conn| conn.query_row("SELECT count(*) FROM track_versions", (), |row| row.get::<_, i64>(0)))
            .await
            .unwrap();
        assert_eq!(stored, 0, "the first batch is still behind the slow write");
        release_tx.send(()).unwrap();
        for expected in 1..3 {
            assert_eq!(started_rx.recv().await, Some(expected));
        }
    };
    let (outcome, ()) = tokio::join!(ingest.run(&provider, false, tx, CancelToken::new()), driver);
    let outcome = outcome.unwrap();
    assert!(outcome.cursor_saved);
    assert_eq!(outcome.missing, 0);
    assert_eq!(outcome.stats.new_versions, 6);
    assert_eq!(cursor(&db, source).await, Some(SyncCursor("new".into())));
    assert_eq!(known_count(&db, source).await, 6);
    assert!(
        max_in_flight.load(Ordering::SeqCst) <= 2,
        "more than two batches in memory"
    );
    assert_eq!(in_flight.load(Ordering::SeqCst), 0);
    slow.await.unwrap();
}

#[tokio::test]
async fn one_bad_item_is_skipped() {
    let (db, rt, source) = fresh().await;
    let mut from_path = track("path.flac", "", 180_000);
    from_path.path = Some("/music/Artist/Album/From Path.flac".into());
    let mut from_item = track("root/Album/From Item.mp3", "", 180_000);
    from_item.path = None;
    let zero = track("zero.flac", "Zero Length", 0);
    let mut unnamed = track("root/.mp3", "", 180_000);
    unnamed.path = None;
    let provider = ScriptProvider::new(
        source,
        vec![Plan {
            since: None,
            steps: vec![Step::Batch(ScanBatch {
                upserts: vec![from_path, from_item, zero, unnamed],
                removed: Vec::new(),
                done: 4,
                total: Some(4),
            })],
            result: Ok(SyncCursor("v1".into())),
        }],
        None,
    );
    let ingest = Ingest::new(db.clone(), rt, None, None);
    let (tx, _rx) = watch::channel(ScanProgress::default());
    let outcome = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    assert_eq!(outcome.stats.new_tracks, 3);
    assert_eq!(outcome.stats.new_versions, 3);
    assert_eq!(outcome.stats.unchanged, 0);
    assert_eq!(outcome.missing, 0);
    assert_eq!(known_count(&db, source).await, 3);
    let repo = LibraryRepo::new(db.clone());
    let path_track = repo.track(track_of(&db, source, "path.flac").await).await.unwrap();
    assert_eq!(path_track.title, "From Path");
    let item_track = repo
        .track(track_of(&db, source, "root/Album/From Item.mp3").await)
        .await
        .unwrap();
    assert_eq!(item_track.title, "From Item");
    let zero_track = repo.track(track_of(&db, source, "zero.flac").await).await.unwrap();
    assert_eq!(zero_track.duration_ms, 0);
    assert!(
        !repo.known(source).await.unwrap().contains_key("root/.mp3"),
        "an item without a usable name is not stored"
    );
}

struct ObservedProvider {
    source: SourceId,
    tracks: Vec<RemoteTrack>,
    progress: Mutex<watch::Receiver<ScanProgress>>,
}

impl ObservedProvider {
    fn current_progress(&self) -> ScanProgress {
        let receiver = self.progress.lock().unwrap();
        *receiver.borrow()
    }
}

impl MediaProvider for ObservedProvider {
    fn source(&self) -> SourceId {
        self.source
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::INDEXABLE
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(async { Err::<Health, CoreError>(CoreError::new(ErrorCode::Unsupported, "no health")) })
    }

    fn scan<'a>(
        &'a self,
        since: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async move {
            assert!(since.is_none());
            let total = u32::try_from(self.tracks.len()).unwrap_or(u32::MAX);
            let mut done = 0u32;
            let mut previous = Instant::now();
            for chunk in self.tracks.chunks(500) {
                done = done.saturating_add(u32::try_from(chunk.len()).unwrap_or(u32::MAX));
                let batch = ScanBatch {
                    upserts: chunk.to_vec(),
                    removed: Vec::new(),
                    done,
                    total: Some(total),
                };
                sink.batch(batch).await?;
                let gap = previous.elapsed();
                previous = Instant::now();
                let seen = self.current_progress();
                assert_eq!(seen.done, done, "progress after every batch");
                assert_eq!(seen.total, Some(total));
                if !cfg!(debug_assertions) {
                    assert!(gap <= Duration::from_millis(250), "progress waited {gap:?}");
                }
            }
            Ok(SyncCursor("done".into()))
        })
    }

    fn resolve<'a>(&'a self, _: &'a str, _: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(async { Err::<StreamSource, CoreError>(CoreError::new(ErrorCode::Unsupported, "no stream")) })
    }
}

#[tokio::test]
async fn ingest_meets_the_budget() {
    let count = if cfg!(debug_assertions) { 2_000 } else { 50_000 };
    let (db, rt, source) = fresh().await;
    let input = library(11, count);
    let (tx, rx) = watch::channel(ScanProgress::default());
    let provider = ObservedProvider {
        source,
        tracks: input,
        progress: Mutex::new(rx),
    };
    let ingest = Ingest::new(db, rt, None, None);
    let start = Instant::now();
    let outcome = ingest.run(&provider, true, tx, CancelToken::new()).await.unwrap();
    let elapsed = start.elapsed();
    assert_eq!(outcome.stats.new_versions as usize, count);
    assert_eq!(outcome.missing, 0);
    assert!(outcome.cursor_saved);
    if !cfg!(debug_assertions) {
        assert!(elapsed < Duration::from_secs(30), "ingest took {elapsed:?}");
    }
    let expected = u32::try_from(count).unwrap();
    let final_progress = provider.current_progress();
    assert_eq!(final_progress.done, expected);
    assert_eq!(final_progress.total, Some(expected));
}

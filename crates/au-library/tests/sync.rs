//! Background sync: one scan per source at a time, two at once, retries, priorities and instant switching.

#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::{Arc, Mutex};

use au_contracts::engine::SourceState;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::model::{AudioFormat, Codec, ReplayGain};
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, Providers, RemoteTrack, ScanSink, SourceConfig, SourceKind, StreamRequest,
    StreamSource, SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};
use au_library::sync::SyncWorker;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::sources::SourceRepo;
use au_testkit::{FakeProvider, FakeProviders, FakeRuntime, START};

fn config(kind: SourceKind, name: &str) -> SourceConfig {
    SourceConfig {
        id: SourceId(0),
        kind,
        name: name.to_owned(),
        enabled: true,
        priority: 0,
        base_url: None,
        username: None,
        options: serde_json::json!({}),
    }
}

async fn fresh() -> (Db, Arc<FakeRuntime>) {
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
    (db, rt)
}

async fn add_source(db: &Db, kind: SourceKind, name: &str) -> SourceId {
    SourceRepo::new(db.clone())
        .add(config(kind, name), START)
        .await
        .unwrap()
}

fn state_of(worker: &SyncWorker, source: SourceId) -> Option<SourceState> {
    let states = worker.states();
    states
        .borrow()
        .iter()
        .find(|(id, _)| *id == source)
        .map(|(_, state)| state.clone())
}

async fn track_count(db: &Db) -> u32 {
    LibraryRepo::new(db.clone()).counts().await.unwrap().tracks
}

async fn known_count(db: &Db, source: SourceId) -> usize {
    LibraryRepo::new(db.clone()).known(source).await.unwrap().len()
}

fn erased<P: MediaProvider + 'static>(provider: &Arc<P>) -> Arc<dyn MediaProvider> {
    provider.clone()
}

fn remote(item: &str, title: &str, duration_ms: u32) -> RemoteTrack {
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

/// `count` tracks with distinct titles and durations, so that no two match into one song.
fn few(count: usize) -> Vec<RemoteTrack> {
    (0..count)
        .map(|index| {
            let step = u32::try_from(index).unwrap_or(u32::MAX);
            remote(
                &format!("item-{index}.flac"),
                &format!("Song {index}"),
                100_000 + step * 1000,
            )
        })
        .collect()
}

#[tokio::test]
async fn one_scan_per_source_two_at_once() {
    let (db, rt) = fresh().await;
    let a = add_source(&db, SourceKind::Local, "A").await;
    let b = add_source(&db, SourceKind::Local, "B").await;
    let c = add_source(&db, SourceKind::Local, "C").await;
    let p1 = Arc::new(FakeProvider::with(few(2)).id(a).latency(rt.clone(), 10));
    let p2 = Arc::new(FakeProvider::with(few(2)).id(b).latency(rt.clone(), 20));
    let p3 = Arc::new(FakeProvider::with(few(2)).id(c).latency(rt.clone(), 40));
    let providers: Arc<dyn Providers> = Arc::new(FakeProviders::new(vec![erased(&p1), erased(&p2), erased(&p3)]));
    let worker = SyncWorker::new(db.clone(), rt.clone(), providers, None, None);

    rt.run_until_idle();
    assert_eq!(p1.calls(), vec!["scan".to_owned()]);
    assert_eq!(p2.calls(), vec!["scan".to_owned()]);
    assert!(p3.calls().is_empty(), "a third source waits for a free slot");
    assert_eq!(
        state_of(&worker, a),
        Some(SourceState::Syncing { done: 0, total: None })
    );
    assert_eq!(
        state_of(&worker, b),
        Some(SourceState::Syncing { done: 0, total: None })
    );
    assert_eq!(state_of(&worker, c), Some(SourceState::Idle));

    rt.advance_ms(10);
    assert_eq!(state_of(&worker, a), Some(SourceState::Idle));
    assert_eq!(
        state_of(&worker, b),
        Some(SourceState::Syncing { done: 0, total: None })
    );
    assert_eq!(
        state_of(&worker, c),
        Some(SourceState::Syncing { done: 0, total: None })
    );
    assert_eq!(p1.calls(), vec!["scan".to_owned()]);
    assert_eq!(p2.calls(), vec!["scan".to_owned()]);
    assert_eq!(p3.calls(), vec!["scan".to_owned()]);

    rt.advance_ms(10);
    assert_eq!(state_of(&worker, b), Some(SourceState::Idle));
    assert!(matches!(state_of(&worker, c), Some(SourceState::Syncing { .. })));

    rt.advance_ms(30);
    assert_eq!(state_of(&worker, c), Some(SourceState::Idle));
    assert_eq!(p1.calls(), vec!["scan".to_owned()]);
    assert_eq!(p2.calls(), vec!["scan".to_owned()]);
    assert_eq!(p3.calls(), vec!["scan".to_owned()]);
    assert_eq!(known_count(&db, a).await, 2);
    assert_eq!(known_count(&db, b).await, 2);
    assert_eq!(known_count(&db, c).await, 2);
}

#[tokio::test]
async fn enabling_is_instant() {
    let (db, rt) = fresh().await;
    let source = add_source(&db, SourceKind::Local, "Folder").await;
    let provider = Arc::new(FakeProvider::with(few(5)).id(source));
    let providers: Arc<dyn Providers> = Arc::new(FakeProviders::new(vec![erased(&provider)]));
    let worker = SyncWorker::new(db.clone(), rt.clone(), providers, None, None);
    rt.run_until_idle();
    assert_eq!(track_count(&db).await, 5);
    assert_eq!(provider.calls(), vec!["scan".to_owned()]);

    worker.set_enabled(source, false).await.unwrap();
    rt.run_until_idle();
    assert_eq!(track_count(&db).await, 0);
    assert_eq!(state_of(&worker, source), Some(SourceState::Idle));

    worker.set_enabled(source, true).await.unwrap();
    assert_eq!(
        track_count(&db).await,
        5,
        "the songs are shown before the worker even wakes up"
    );
    rt.run_until_idle();
    assert_eq!(track_count(&db).await, 5);
    assert_eq!(
        provider.calls(),
        vec!["scan".to_owned()],
        "showing a source again needs no scan"
    );
    assert_eq!(state_of(&worker, source), Some(SourceState::Idle));
}

#[tokio::test]
async fn offline_source_retries_later() {
    let (db, rt) = fresh().await;
    let source = add_source(&db, SourceKind::Local, "Unplugged").await;
    let provider = Arc::new(FakeProvider::with(few(3)).id(source));
    provider.go_offline(true);
    let providers: Arc<dyn Providers> = Arc::new(FakeProviders::new(vec![erased(&provider)]));
    let worker = SyncWorker::new(db.clone(), rt.clone(), providers, None, None);
    rt.run_until_idle();
    assert_eq!(provider.calls().len(), 1);
    assert_eq!(state_of(&worker, source), Some(SourceState::Offline));

    let minute = 60_000u64;
    let mut expected = 1;
    for delay in [minute, 5 * minute, 15 * minute, 60 * minute] {
        rt.advance_ms(delay - 1);
        assert_eq!(provider.calls().len(), expected, "not before the backoff ends");
        rt.advance_ms(1);
        expected += 1;
        assert_eq!(provider.calls().len(), expected, "one try when the backoff ends");
        assert_eq!(state_of(&worker, source), Some(SourceState::Offline));
    }
    rt.advance_ms(60 * minute - 1);
    assert_eq!(provider.calls().len(), 5);
    rt.advance_ms(1);
    assert_eq!(provider.calls().len(), 6, "the last step stays at sixty minutes");
    assert_eq!(state_of(&worker, source), Some(SourceState::Offline));

    provider.go_offline(false);
    worker.network_back();
    rt.run_until_idle();
    assert_eq!(provider.calls().len(), 7, "coming back online scans at once");
    assert_eq!(state_of(&worker, source), Some(SourceState::Idle));
    assert_eq!(track_count(&db).await, 3);
}

#[tokio::test]
async fn playback_has_priority() {
    let (db, rt) = fresh().await;
    let source = add_source(&db, SourceKind::Local, "Big").await;
    let provider = Arc::new(FakeProvider::with(few(600)).id(source).latency(rt.clone(), 10));
    let providers: Arc<dyn Providers> = Arc::new(FakeProviders::new(vec![erased(&provider)]));
    let worker = SyncWorker::new(db.clone(), rt.clone(), providers, None, None);
    rt.run_until_idle();
    rt.advance_ms(10);
    assert_eq!(known_count(&db, source).await, 500);
    assert_eq!(
        state_of(&worker, source),
        Some(SourceState::Syncing {
            done: 500,
            total: Some(600)
        })
    );

    worker.audio_loading(true);
    rt.run_until_idle();
    rt.advance_ms(10);
    assert_eq!(known_count(&db, source).await, 500);
    assert_eq!(
        state_of(&worker, source),
        Some(SourceState::Syncing {
            done: 500,
            total: Some(600)
        })
    );
    rt.advance_ms(60_000);
    assert_eq!(known_count(&db, source).await, 500, "nothing passes while audio loads");
    assert_eq!(
        state_of(&worker, source),
        Some(SourceState::Syncing {
            done: 500,
            total: Some(600)
        })
    );

    worker.audio_loading(false);
    rt.run_until_idle();
    assert_eq!(known_count(&db, source).await, 600);
    assert_eq!(state_of(&worker, source), Some(SourceState::Idle));
    assert_eq!(provider.calls(), vec!["scan".to_owned()]);
}

#[tokio::test]
async fn needs_login_stops_retrying() {
    let (db, rt) = fresh().await;
    let source = add_source(&db, SourceKind::Subsonic, "Private").await;
    let provider = Arc::new(FakeProvider::with(few(2)).id(source));
    provider.fail_next(CoreError::new(ErrorCode::Unauthorized, "the password has changed"));
    let providers: Arc<dyn Providers> = Arc::new(FakeProviders::new(vec![erased(&provider)]));
    let worker = SyncWorker::new(db.clone(), rt.clone(), providers, None, None);
    rt.run_until_idle();
    assert_eq!(provider.calls(), vec!["scan".to_owned()]);
    assert_eq!(state_of(&worker, source), Some(SourceState::NeedsLogin));

    rt.advance_ms(3 * 60 * 60 * 1000);
    assert_eq!(provider.calls().len(), 1, "no retry while a login is needed");
    worker.request(source, true);
    worker.folder_changed(source);
    worker.network_back();
    worker.focused();
    rt.run_until_idle();
    rt.advance_ms(60 * 60 * 1000);
    assert_eq!(provider.calls().len(), 1);
    assert_eq!(state_of(&worker, source), Some(SourceState::NeedsLogin));

    worker.secret_changed(source);
    rt.run_until_idle();
    assert_eq!(provider.calls().len(), 2, "a new secret tries at once");
    assert_eq!(state_of(&worker, source), Some(SourceState::Idle));
    assert_eq!(track_count(&db).await, 2);
}

#[tokio::test]
async fn a_request_during_a_scan_runs_after_it() {
    let (db, rt) = fresh().await;
    let source = add_source(&db, SourceKind::Subsonic, "Slow").await;
    SourceRepo::new(db.clone())
        .scanned(source, Some(SyncCursor("c0".into())), START)
        .await
        .unwrap();
    let provider = Arc::new(RecordingProvider::new(source, rt.clone(), 20));
    let providers: Arc<dyn Providers> = Arc::new(FakeProviders::new(vec![erased(&provider)]));
    let worker = SyncWorker::new(db.clone(), rt.clone(), providers, None, None);
    rt.run_until_idle();
    assert!(
        provider.seen().is_empty(),
        "a server scanned just now waits for its slot"
    );

    worker.request(source, false);
    rt.run_until_idle();
    assert_eq!(provider.seen(), vec![Some(SyncCursor("c0".into()))]);

    worker.request(source, true);
    worker.request(source, false);
    rt.run_until_idle();
    rt.advance_ms(20);
    let seen = provider.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0], Some(SyncCursor("c0".into())));
    assert_eq!(seen[1], None, "the full request was remembered and stays full");

    rt.advance_ms(20);
    assert_eq!(provider.seen().len(), 2);
    assert_eq!(state_of(&worker, source), Some(SourceState::Idle));
}

#[tokio::test]
async fn removing_a_source_stops_its_scan_within_one_batch() {
    let (db, rt) = fresh().await;
    let source = add_source(&db, SourceKind::Local, "Leaving").await;
    let provider = Arc::new(FakeProvider::with(few(600)).id(source).latency(rt.clone(), 10));
    let providers: Arc<dyn Providers> = Arc::new(FakeProviders::new(vec![erased(&provider)]));
    let worker = SyncWorker::new(db.clone(), rt.clone(), providers, None, None);
    rt.run_until_idle();
    rt.advance_ms(10);
    assert_eq!(known_count(&db, source).await, 500);

    worker.source_removed(source);
    rt.run_until_idle();
    assert_eq!(state_of(&worker, source), None);
    rt.advance_ms(60_000);
    assert_eq!(
        known_count(&db, source).await,
        500,
        "no batch after the one that was already stored"
    );
    assert_eq!(provider.calls(), vec!["scan".to_owned()]);
}

#[tokio::test]
async fn folder_changes_wait_for_quiet_and_at_most_thirty_seconds() {
    let (db, rt) = fresh().await;
    let source = add_source(&db, SourceKind::Local, "Watched").await;
    let provider = Arc::new(FakeProvider::with(few(2)).id(source));
    let providers: Arc<dyn Providers> = Arc::new(FakeProviders::new(vec![erased(&provider)]));
    let worker = SyncWorker::new(db.clone(), rt.clone(), providers, None, None);
    rt.run_until_idle();
    assert_eq!(provider.calls().len(), 1, "a local folder is scanned at start");

    worker.folder_changed(source);
    rt.run_until_idle();
    rt.advance_ms(1_500);
    assert_eq!(provider.calls().len(), 1);
    worker.folder_changed(source);
    rt.run_until_idle();
    rt.advance_ms(1_500);
    assert_eq!(provider.calls().len(), 1, "less than two seconds of quiet so far");
    rt.advance_ms(500);
    assert_eq!(provider.calls().len(), 2, "two quiet seconds scan once");

    worker.folder_changed(source);
    rt.run_until_idle();
    for _ in 0..29 {
        rt.advance_ms(1_000);
        worker.folder_changed(source);
        rt.run_until_idle();
    }
    assert_eq!(
        provider.calls().len(),
        2,
        "changes keep coming before two quiet seconds"
    );
    rt.advance_ms(1_000);
    assert_eq!(
        provider.calls().len(),
        3,
        "thirty seconds after the first change it scans anyway"
    );
}

#[tokio::test]
async fn servers_sync_every_thirty_minutes() {
    let (db, rt) = fresh().await;
    let source = add_source(&db, SourceKind::Subsonic, "Server").await;
    let provider = Arc::new(FakeProvider::with(few(2)).id(source));
    let providers: Arc<dyn Providers> = Arc::new(FakeProviders::new(vec![erased(&provider)]));
    let worker = SyncWorker::new(db.clone(), rt.clone(), providers, None, None);
    rt.run_until_idle();
    assert_eq!(provider.calls().len(), 1, "a server never scanned starts at once");

    let half_hour = 30 * 60_000u64;
    rt.advance_ms(half_hour - 1);
    assert_eq!(provider.calls().len(), 1);
    rt.advance_ms(1);
    assert_eq!(provider.calls().len(), 2);
    rt.advance_ms(half_hour - 1);
    assert_eq!(provider.calls().len(), 2);
    rt.advance_ms(1);
    assert_eq!(provider.calls().len(), 3);
    assert_eq!(state_of(&worker, source), Some(SourceState::Idle));
}

#[tokio::test]
async fn a_server_waits_from_its_stored_last_scan() {
    let (db, rt) = fresh().await;
    let source = add_source(&db, SourceKind::Subsonic, "Server").await;
    SourceRepo::new(db.clone())
        .scanned(source, None, START - 25 * 60_000)
        .await
        .unwrap();
    let provider = Arc::new(FakeProvider::with(few(2)).id(source));
    let providers: Arc<dyn Providers> = Arc::new(FakeProviders::new(vec![erased(&provider)]));
    let worker = SyncWorker::new(db.clone(), rt.clone(), providers, None, None);
    rt.run_until_idle();
    assert!(provider.calls().is_empty(), "the last scan was 25 minutes ago");

    rt.advance_ms(25 * 60_000 - 1);
    assert!(provider.calls().is_empty());
    rt.advance_ms(1);
    assert_eq!(provider.calls().len(), 1);
    assert_eq!(state_of(&worker, source), Some(SourceState::Idle));
}

#[tokio::test]
async fn focus_syncs_servers_after_ten_minutes_away() {
    let (db, rt) = fresh().await;
    let local = add_source(&db, SourceKind::Local, "Folder").await;
    let server = add_source(&db, SourceKind::Subsonic, "Server").await;
    let local_provider = Arc::new(FakeProvider::with(few(2)).id(local));
    let server_provider = Arc::new(FakeProvider::with(few(2)).id(server));
    let providers: Arc<dyn Providers> = Arc::new(FakeProviders::new(vec![
        erased(&local_provider),
        erased(&server_provider),
    ]));
    let worker = SyncWorker::new(db.clone(), rt.clone(), providers, None, None);
    rt.run_until_idle();
    assert_eq!(local_provider.calls().len(), 1);
    assert_eq!(server_provider.calls().len(), 1);

    rt.advance_ms(9 * 60_000);
    worker.focused();
    rt.run_until_idle();
    assert_eq!(
        server_provider.calls().len(),
        1,
        "less than ten minutes away changes nothing"
    );

    rt.advance_ms(10 * 60_000);
    worker.focused();
    rt.run_until_idle();
    assert_eq!(
        server_provider.calls().len(),
        2,
        "ten minutes away scans servers on focus"
    );
    assert_eq!(local_provider.calls().len(), 1, "focus does not scan local folders");
    assert_eq!(state_of(&worker, server), Some(SourceState::Idle));
}

struct RecordingProvider {
    source: SourceId,
    rt: Arc<dyn Runtime>,
    delay_ms: u64,
    since: Mutex<Vec<Option<SyncCursor>>>,
}

impl RecordingProvider {
    fn new(source: SourceId, rt: Arc<dyn Runtime>, delay_ms: u64) -> Self {
        Self {
            source,
            rt,
            delay_ms,
            since: Mutex::new(Vec::new()),
        }
    }

    fn seen(&self) -> Vec<Option<SyncCursor>> {
        self.since.lock().unwrap().clone()
    }
}

impl MediaProvider for RecordingProvider {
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
        Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "no health")) })
    }

    fn scan<'a>(
        &'a self,
        since: Option<SyncCursor>,
        _sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async move {
            self.since.lock().unwrap().push(since.clone());
            self.rt.sleep_ms(self.delay_ms).await;
            Ok(since.unwrap_or_else(|| SyncCursor("full".into())))
        })
    }

    fn resolve<'a>(
        &'a self,
        _item: &'a str,
        _request: &'a StreamRequest,
    ) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "no stream")) })
    }
}

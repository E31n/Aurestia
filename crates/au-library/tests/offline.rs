//! Downloads and the playback cache.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use au_contracts::engine::{DownloadItem, DownloadState, PlayStatus, PlaybackSlice, Quality, TrackFilter, TrackSort};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs, VersionId};
use au_contracts::model::{AudioFormat, Availability, Codec, ReplayGain};
use au_contracts::platform::{Dirs, Files, Network, Private};
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, Providers, RemoteTrack, ScanSink, SourceConfig, SourceKind, StreamRequest,
    StreamSource, SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_library::matching::key_track;
use au_library::offline::{CACHE_KIND, FreeBytes, Limits, Offline, OfflineConfig};
use au_net::http::{Net, NetConfig};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::media::MediaRepo;
use au_store::sources::SourceRepo;
use au_testkit::{FakeFiles, FakeProviders, FixtureServer, Route, START};
use tokio::sync::watch;

struct TokioRuntime {
    started: Instant,
}

impl TokioRuntime {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            started: Instant::now(),
        })
    }
}

impl Runtime for TokioRuntime {
    fn spawn(&self, _name: &'static str, task: BoxFut<'static, ()>) -> TaskHandle {
        let handle = tokio::spawn(task).abort_handle();
        TaskHandle::new(move || handle.abort())
    }

    fn sleep_ms(&self, ms: u64) -> BoxFut<'static, ()> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        })
    }

    fn unix_ms(&self) -> UnixMs {
        let elapsed = i64::try_from(self.mono_ms()).unwrap_or(0);
        START.saturating_add(elapsed)
    }

    fn mono_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

fn audio_format(codec: Codec) -> AudioFormat {
    match codec {
        Codec::Flac => AudioFormat {
            codec,
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            bitrate_kbps: None,
        },
        _ => AudioFormat {
            codec,
            sample_rate_hz: Some(48_000),
            bit_depth: None,
            channels: Some(2),
            bitrate_kbps: Some(160),
        },
    }
}

fn source_config(name: &str) -> SourceConfig {
    SourceConfig {
        id: SourceId(0),
        kind: SourceKind::Subsonic,
        name: name.to_owned(),
        enabled: true,
        priority: 0,
        base_url: Some("https://music.example.test".to_owned()),
        username: None,
        options: serde_json::json!({}),
    }
}

async fn open_db(rt: Arc<dyn Runtime>) -> Db {
    Db::open(
        DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        },
        rt,
    )
    .await
    .unwrap()
}

async fn add_source(db: &Db, name: &str) -> SourceId {
    SourceRepo::new(db.clone())
        .add(source_config(name), START)
        .await
        .unwrap()
}

fn remote(
    item: &str,
    title: &str,
    artist: &str,
    album: &str,
    track_no: Option<u16>,
    codec: Codec,
    duration_ms: u32,
) -> RemoteTrack {
    RemoteTrack {
        item: item.to_owned(),
        title: title.to_owned(),
        artists: vec![artist.to_owned()],
        album: Some(album.to_owned()),
        album_artist: Some(artist.to_owned()),
        disc_no: Some(1),
        track_no,
        year: Some(2024),
        genres: Vec::new(),
        duration_ms,
        format: audio_format(codec),
        size_bytes: None,
        path: Some(format!("/music/{item}")),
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

async fn add_track(db: &Db, source: SourceId, remote: RemoteTrack) -> (TrackId, VersionId) {
    let item = remote.item.clone();
    let keyed = key_track(source, &remote, None);
    LibraryRepo::new(db.clone()).upsert(source, vec![keyed]).await.unwrap();
    let page = LibraryRepo::new(db.clone())
        .tracks(TrackFilter::All, TrackSort::default(), 0, 500)
        .await
        .unwrap();
    let track = page
        .items
        .into_iter()
        .find(|track| track.versions.iter().any(|version| version.item == item))
        .expect("track");
    let version = track
        .versions
        .iter()
        .find(|version| version.item == item)
        .expect("version")
        .id;
    (track.id, version)
}

struct HttpProvider {
    source: SourceId,
    url: Arc<Mutex<String>>,
    format: AudioFormat,
    supports_range: bool,
    content_length: Option<u64>,
    resolves: Arc<AtomicUsize>,
}

impl HttpProvider {
    fn new(source: SourceId, url: &str, format: AudioFormat) -> Self {
        Self {
            source,
            url: Arc::new(Mutex::new(url.to_owned())),
            format,
            supports_range: true,
            content_length: None,
            resolves: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn set_url(&self, url: &str) {
        *self.url.lock().unwrap() = url.to_owned();
    }

    fn resolves(&self) -> usize {
        self.resolves.load(Ordering::Relaxed)
    }
}

impl MediaProvider for HttpProvider {
    fn source(&self) -> SourceId {
        self.source
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Subsonic
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::empty()
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "no health")) })
    }

    fn scan<'a>(
        &'a self,
        _since: Option<SyncCursor>,
        _sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "no scan")) })
    }

    fn resolve<'a>(
        &'a self,
        item: &'a str,
        _request: &'a StreamRequest,
    ) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        self.resolves.fetch_add(1, Ordering::Relaxed);
        let base = self.url.lock().unwrap().clone();
        let url = format!("{base}/{item}");
        let format = self.format;
        let supports_range = self.supports_range;
        let content_length = self.content_length;
        Box::pin(async move {
            Ok(StreamSource::Http {
                url: Private::new(url),
                headers: Vec::new(),
                supports_range,
                content_length,
                expires_at: None,
                format,
            })
        })
    }
}

struct Kit {
    rt: Arc<dyn Runtime>,
    db: Db,
    files: Arc<FakeFiles>,
    net: Arc<Net>,
    source: SourceId,
}

impl Kit {
    async fn new() -> Self {
        let rt: Arc<dyn Runtime> = TokioRuntime::new();
        let db = open_db(rt.clone()).await;
        let source = add_source(&db, "Server").await;
        let files = FakeFiles::new();
        let net = Net::new(NetConfig::default(), rt.clone());
        Self {
            rt,
            db,
            files,
            net,
            source,
        }
    }

    async fn add(&self, track: RemoteTrack) -> (TrackId, VersionId) {
        add_track(&self.db, self.source, track).await
    }

    fn offline(&self, provider: Arc<dyn MediaProvider>, network: watch::Receiver<Network>, limits: Limits) -> Offline {
        let providers: Arc<dyn Providers> = Arc::new(FakeProviders::new(vec![provider]));
        let files: Arc<dyn Files> = self.files.clone();
        Offline::new(OfflineConfig {
            db: self.db.clone(),
            rt: self.rt.clone(),
            net: self.net.clone(),
            files,
            providers,
            network,
            dirs: Dirs {
                data: "/data".into(),
                cache: "/cache".into(),
                logs: "/logs".into(),
            },
            limits,
            tags: None,
        })
    }
}

fn plain_limits() -> Limits {
    Limits {
        cache_bytes: 16 << 20,
        ..Limits::default()
    }
}

fn free_space_limits(bytes: u64) -> Limits {
    let free: FreeBytes = Arc::new(move || Some(bytes));
    Limits {
        free_bytes: Some(free),
        ..plain_limits()
    }
}

async fn wait_state(
    items: &mut watch::Receiver<Vec<DownloadItem>>,
    version: VersionId,
    state: DownloadState,
) -> DownloadItem {
    loop {
        let found = {
            let current = items.borrow_and_update();
            current.iter().find(|item| item.version == version).cloned()
        };
        if let Some(item) = found {
            if item.state == state {
                return item;
            }
            if item.state == DownloadState::Failed && state != DownloadState::Failed {
                panic!("download failed: {:?}", item.error);
            }
            if item.state == DownloadState::Paused && state != DownloadState::Paused {
                panic!("download paused: {:?}", item.error);
            }
        }
        if items.changed().await.is_err() {
            panic!("the offline worker stopped");
        }
    }
}

async fn wait_part_len(files: &FakeFiles, expected: u64) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        for path in files.paths() {
            if !path.ends_with(".part") {
                continue;
            }
            let Ok(bytes) = files.read(&path).await else { continue };
            if bytes.len() as u64 == expected {
                return;
            }
        }
        assert!(Instant::now() < deadline, "the part never reached {expected} bytes");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

async fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if ready() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

#[tokio::test]
async fn resumes_after_restart() {
    let kit = Kit::new().await;
    let bytes: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    let (_, version) = kit
        .add(remote(
            "song",
            "Title",
            "Artist",
            "Album",
            Some(1),
            Codec::Flac,
            120_000,
        ))
        .await;
    let server = FixtureServer::start(vec![
        Route::new("/song", bytes.clone())
            .header("ETag", "\"tag-1\"")
            .cut_after(4096)
            .delay_ms(60),
    ])
    .await;
    let provider = Arc::new(HttpProvider::new(kit.source, &server.url(), audio_format(Codec::Flac)));
    let (network_tx, network_rx) = watch::channel(Network::Unmetered);
    let limits = plain_limits();
    let offline = kit.offline(provider.clone(), network_rx.clone(), limits.clone());
    offline.ready().await;
    offline.enqueue(vec![version], Quality::Original);
    wait_part_len(&kit.files, 4096).await;
    drop(offline);
    tokio::time::sleep(Duration::from_millis(5)).await;

    let offline = kit.offline(provider.clone(), network_rx, limits);
    offline.ready().await;
    let mut items = offline.items();
    let item = wait_state(&mut items, version, DownloadState::Done).await;
    assert_eq!(item.bytes_done, bytes.len() as u64);
    assert_eq!(item.bytes_total, Some(bytes.len() as u64));

    let requests = server.requests();
    let ranged: Vec<_> = requests
        .iter()
        .filter(|request| request.header("range").is_some())
        .collect();
    assert!(!ranged.is_empty(), "no range request was sent");
    let expected_range = "bytes=4096-";
    assert_eq!(ranged[0].header("range"), Some(expected_range));
    assert_eq!(ranged[0].header("if-range"), Some("\"tag-1\""));
    let path = offline.local_path(version).expect("no local path");
    assert_eq!(kit.files.read(&path).await.unwrap(), bytes);
    drop(network_tx);
}

async fn changed_file_case(with_etag: bool) {
    let kit = Kit::new().await;
    let first: Vec<u8> = (0..6_000u32).map(|i| (i % 211) as u8).collect();
    let second_len = if with_etag { 6_000usize } else { 7_000usize };
    let second: Vec<u8> = (0..second_len as u32).map(|i| ((i * 7 + 3) % 251) as u8).collect();
    let first_route = Route::new("/song", first.clone()).cut_after(1500).delay_ms(60);
    let first_route = if with_etag {
        first_route.header("ETag", "\"one\"")
    } else {
        first_route
    };
    let server_a = FixtureServer::start(vec![first_route]).await;
    let (_, version) = kit
        .add(remote(
            "song",
            "Title",
            "Artist",
            "Album",
            Some(1),
            Codec::Flac,
            120_000,
        ))
        .await;
    let provider = Arc::new(HttpProvider::new(
        kit.source,
        &server_a.url(),
        audio_format(Codec::Flac),
    ));
    let (network_tx, network_rx) = watch::channel(Network::Unmetered);
    let limits = plain_limits();
    let offline = kit.offline(provider.clone(), network_rx.clone(), limits.clone());
    offline.ready().await;
    offline.enqueue(vec![version], Quality::Original);
    wait_part_len(&kit.files, 1500).await;
    drop(offline);
    tokio::time::sleep(Duration::from_millis(5)).await;

    let second_route = Route::new("/song", second.clone());
    let second_route = if with_etag {
        second_route.header("ETag", "\"two\"")
    } else {
        second_route
    };
    let server_b = FixtureServer::start(vec![second_route]).await;
    provider.set_url(&server_b.url());
    let offline = kit.offline(provider.clone(), network_rx, limits);
    offline.ready().await;
    let mut items = offline.items();
    let item = wait_state(&mut items, version, DownloadState::Done).await;
    assert_eq!(item.bytes_done, second.len() as u64);
    let path = offline.local_path(version).expect("no local path");
    assert_eq!(kit.files.read(&path).await.unwrap(), second);
    let requests = server_b.requests();
    assert!(
        requests.iter().any(|request| request.header("range").is_some()),
        "the old part was not offered for resume"
    );
    assert!(
        requests.iter().any(|request| request.header("range").is_none()),
        "the changed file was not fetched from the start"
    );
    drop(network_tx);
}

#[tokio::test]
async fn restarts_when_file_changed() {
    changed_file_case(true).await;
    changed_file_case(false).await;
}

#[tokio::test]
async fn full_disk_pauses_with_reason() {
    let kit = Kit::new().await;
    let bytes: Vec<u8> = (0..4_000u32).map(|i| (i % 239) as u8).collect();
    let (_, version) = kit
        .add(remote(
            "song",
            "Title",
            "Artist",
            "Album",
            Some(1),
            Codec::Flac,
            120_000,
        ))
        .await;
    let server = FixtureServer::start(vec![Route::new("/song", bytes.clone())]).await;
    let provider = Arc::new(HttpProvider::new(kit.source, &server.url(), audio_format(Codec::Flac)));
    let (_network_tx, network_rx) = watch::channel(Network::Unmetered);
    let offline = kit.offline(provider.clone(), network_rx.clone(), plain_limits());
    offline.ready().await;
    kit.files.fill_up(true);
    offline.enqueue(vec![version], Quality::Original);
    let mut items = offline.items();
    let paused = wait_state(&mut items, version, DownloadState::Paused).await;
    let error = paused.error.expect("a paused download needs a reason");
    assert_eq!(error.code, ErrorCode::StorageFull);
    assert!(!error.message.is_empty());
    assert!(!kit.files.paths().iter().any(|path| path.ends_with(".flac")));
    let record = MediaRepo::new(kit.db.clone())
        .download(version)
        .await
        .unwrap()
        .expect("download record");
    assert_eq!(record.state, DownloadState::Paused);
    assert_eq!(record.error.expect("saved reason").code, ErrorCode::StorageFull);
    assert!(offline.paused(), "a full disk leaves downloads paused");
    drop(offline);

    kit.files.fill_up(false);
    let (_, version2) = kit
        .add(remote(
            "song2",
            "Other",
            "Artist",
            "Album",
            Some(2),
            Codec::Flac,
            120_000,
        ))
        .await;
    let server2 = FixtureServer::start(vec![Route::new("/song2", bytes.clone())]).await;
    let provider2 = Arc::new(HttpProvider::new(kit.source, &server2.url(), audio_format(Codec::Flac)));
    let limits = Limits {
        reserve_bytes: Limits::RESERVE_BYTES,
        ..free_space_limits(Limits::RESERVE_BYTES)
    };
    let offline = kit.offline(provider2, network_rx, limits);
    offline.ready().await;
    offline.enqueue(vec![version2], Quality::Original);
    let mut items = offline.items();
    let paused = wait_state(&mut items, version2, DownloadState::Paused).await;
    assert_eq!(
        paused.error.expect("a paused download needs a reason").code,
        ErrorCode::StorageFull
    );
    assert_eq!(paused.bytes_done, 0);
    assert!(
        !kit.files
            .paths()
            .iter()
            .any(|path| path.ends_with(".flac") || path.ends_with(".part")),
        "the reserve was not kept"
    );
}

#[tokio::test]
async fn successful_login_page_is_not_saved_as_music() {
    expect_corrupt_download(Route::new("/song", "<html></html>").kind("Text/HTML; charset=utf-8")).await;
}

#[tokio::test]
async fn mislabeled_page_or_empty_response_is_not_saved_as_music() {
    expect_corrupt_download(Route::new("/song", "\u{feff}  <!DOCTYPE HTML><html>").kind("audio/flac")).await;
    expect_corrupt_download(Route::new("/song", "").kind("audio/flac")).await;
}

async fn expect_corrupt_download(route: Route) {
    let kit = Kit::new().await;
    let (_, version) = kit
        .add(remote("song", "Title", "Artist", "Album", None, Codec::Flac, 120_000))
        .await;
    let server = FixtureServer::start(vec![route]).await;
    let provider = Arc::new(HttpProvider::new(kit.source, &server.url(), audio_format(Codec::Flac)));
    let (_network_tx, network_rx) = watch::channel(Network::Unmetered);
    let offline = kit.offline(provider, network_rx, plain_limits());
    offline.ready().await;
    offline.enqueue(vec![version], Quality::Original);
    let mut items = offline.items();
    let failed = tokio::time::timeout(
        Duration::from_secs(5),
        wait_state(&mut items, version, DownloadState::Failed),
    )
    .await
    .unwrap();
    assert_eq!(failed.error.unwrap().code, ErrorCode::Corrupt);
    assert_eq!(failed.bytes_done, 0);
    assert!(offline.local_path(version).is_none());
}

#[tokio::test]
async fn downloaded_plays_offline() {
    let kit = Kit::new().await;
    let source_b = add_source(&kit.db, "Second").await;
    let bytes: Vec<u8> = (0..5_000u32).map(|i| (i % 233) as u8).collect();
    let (track_id, version_a) = kit
        .add(remote(
            "song",
            "Title",
            "Artist",
            "Album",
            Some(1),
            Codec::Flac,
            120_000,
        ))
        .await;
    let second = remote("song", "Title", "Artist", "Album", Some(1), Codec::Opus, 120_000);
    let keyed = key_track(source_b, &second, None);
    LibraryRepo::new(kit.db.clone())
        .upsert(source_b, vec![keyed])
        .await
        .unwrap();
    let track = LibraryRepo::new(kit.db.clone()).track(track_id).await.unwrap();
    assert_eq!(track.versions.len(), 2);
    let version_b = track
        .versions
        .iter()
        .find(|version| version.source == source_b)
        .expect("second version")
        .id;
    assert_eq!(
        track.versions[0].id, version_a,
        "the lossless version plays first before the download"
    );

    let server = FixtureServer::start(vec![Route::new("/song", bytes.clone())]).await;
    let provider = Arc::new(HttpProvider::new(source_b, &server.url(), audio_format(Codec::Opus)));
    let (_network_tx, network_rx) = watch::channel(Network::Unmetered);
    let offline = kit.offline(provider, network_rx, plain_limits());
    offline.ready().await;
    offline.enqueue(vec![version_b], Quality::Original);
    let mut items = offline.items();
    let done = wait_state(&mut items, version_b, DownloadState::Done).await;
    assert_eq!(done.bytes_done, bytes.len() as u64);
    let path = offline.local_path(version_b).expect("no local path");
    assert_eq!(path, "/data/downloads/Artist/Album/01 Title.opus");
    assert_eq!(kit.files.read(&path).await.unwrap(), bytes);

    let track = LibraryRepo::new(kit.db.clone()).track(track_id).await.unwrap();
    assert_eq!(track.versions[0].id, version_b);
    assert_eq!(track.versions[0].availability, Availability::Downloaded);
    assert_eq!(track.versions[1].id, version_a);
    assert_eq!(track.versions[1].availability, Availability::Online);
    let record = MediaRepo::new(kit.db.clone())
        .download(version_b)
        .await
        .unwrap()
        .expect("download record");
    assert_eq!(record.state, DownloadState::Done);
    assert_eq!(record.path, Some(path));
}

#[tokio::test]
async fn cache_respects_limit_and_pins() {
    let kit = Kit::new().await;
    let (_, version_a) = kit
        .add(remote("one", "One", "Artist", "Album", Some(1), Codec::Flac, 100_000))
        .await;
    let (_, version_b) = kit
        .add(remote("two", "Two", "Artist", "Album", Some(2), Codec::Flac, 110_000))
        .await;
    let provider = Arc::new(HttpProvider::new(
        kit.source,
        "https://unused.example",
        audio_format(Codec::Flac),
    ));
    let (_network_tx, network_rx) = watch::channel(Network::Unmetered);
    let limits = Limits {
        cache_bytes: 10_000,
        ..plain_limits()
    };
    let offline = kit.offline(provider.clone(), network_rx, limits);
    offline.ready().await;
    let incoming_a = vec![1u8; 1000];
    let incoming_b = vec![2u8; 1000];
    kit.files.write("/data/incoming/a", incoming_a.clone()).await.unwrap();
    kit.files.write("/data/incoming/b", incoming_b.clone()).await.unwrap();

    offline.offer_cache(version_a, "/data/incoming/a".into());
    wait_until("the first cached file", || offline.local_path(version_a).is_some()).await;
    let path_a = offline.local_path(version_a).unwrap();
    assert!(path_a.starts_with("/cache/playback/"));
    assert!(path_a.ends_with(".flac"));
    assert_eq!(kit.files.read(&path_a).await.unwrap(), incoming_a);
    let entries = MediaRepo::new(kit.db.clone()).cache_entries(CACHE_KIND).await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].key, version_a.0.to_string());
    assert_eq!(entries[0].path, path_a);
    assert_eq!(entries[0].bytes, 1000);
    assert_eq!(offline.cache_bytes(), 1000);

    // Raising a cached song to a download copies nothing and asks no source.
    let before = kit.files.paths();
    offline.enqueue(vec![version_a], Quality::Original);
    let mut items = offline.items();
    let done = wait_state(&mut items, version_a, DownloadState::Done).await;
    assert_eq!(done.bytes_done, 1000);
    assert_eq!(provider.resolves(), 0, "a cached song was fetched again");
    assert_eq!(offline.local_path(version_a), Some(path_a.clone()));
    assert_eq!(kit.files.paths(), before, "promoting the cache made another file");
    let record = MediaRepo::new(kit.db.clone())
        .download(version_a)
        .await
        .unwrap()
        .expect("download record");
    assert_eq!(record.state, DownloadState::Done);
    assert_eq!(record.path, Some(path_a.clone()));
    assert!(!kit.files.paths().iter().any(|path| path.contains("/downloads/")));

    offline.offer_cache(version_b, "/data/incoming/b".into());
    wait_until("the second cached file", || offline.local_path(version_b).is_some()).await;
    let path_b = offline.local_path(version_b).unwrap();
    assert_ne!(path_a, path_b);
    assert_eq!(kit.files.read(&path_b).await.unwrap(), incoming_b);
    assert_eq!(offline.cache_bytes(), 2000);

    // The pinned download survives; the unpinned copy makes room.
    offline.set_cache_limit(1000);
    wait_until("the cache to shrink", || offline.local_path(version_b).is_none()).await;
    assert_eq!(offline.local_path(version_a), Some(path_a.clone()));
    assert!(kit.files.read(&path_a).await.is_ok());
    assert!(kit.files.read(&path_b).await.is_err());
    assert_eq!(offline.cache_bytes(), 1000);
    let left = MediaRepo::new(kit.db.clone()).cache_entries(CACHE_KIND).await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].path, path_a);
}

#[tokio::test]
async fn playback_window_retires_old_copies_and_rejects_late_offers() {
    let kit = Kit::new().await;
    let provider = Arc::new(HttpProvider::new(
        kit.source,
        "https://unused.example",
        audio_format(Codec::Flac),
    ));
    let (_network_tx, network_rx) = watch::channel(Network::Unmetered);
    let offline = kit.offline(provider, network_rx, plain_limits());
    offline.ready().await;
    let mut ids = Vec::new();
    for title in ["one", "two", "three", "four"] {
        let (_, version) = kit
            .add(remote(title, title, "Artist", "Album", None, Codec::Flac, 100_000))
            .await;
        ids.push(version);
    }
    kit.files.write("/data/incoming/song", vec![8; 50]).await.unwrap();
    let offer = |version| offline.offer_cache(version, "/data/incoming/song".into());
    offline.retain_cache([Some(ids[0]), Some(ids[1]), Some(ids[2])]);
    for &version in &ids[..3] {
        offer(version);
    }
    wait_until("three cached songs", || offline.cache_bytes() == 150).await;
    let path = offline.local_path(ids[0]).unwrap();
    offline.retain_cache([Some(ids[1]), Some(ids[2]), Some(ids[3])]);
    offer(ids[0]);
    offer(ids[3]);
    wait_until("moved to the next song", || offline.local_path(ids[3]).is_some()).await;
    assert!(offline.local_path(ids[0]).is_none());
    assert!(kit.files.read(&path).await.is_err());
    assert_eq!(offline.cache_bytes(), 150);
    offline.retain_cache([None; 3]);
    wait_until("switch to RAM", || offline.cache_bytes() == 0).await;
    assert!(kit.files.read("/data/incoming/song").await.is_ok());
}

#[tokio::test]
async fn manual_clear_only_removes_unpinned_playback_copies() {
    let kit = Kit::new().await;
    let (_, pinned) = kit
        .add(remote("one", "One", "Artist", "Album", Some(1), Codec::Flac, 100_000))
        .await;
    let (_, disposable) = kit
        .add(remote("two", "Two", "Artist", "Album", Some(2), Codec::Flac, 110_000))
        .await;
    let repo = MediaRepo::new(kit.db.clone());
    let pin_path = format!("/cache/playback/{}.flac", pinned.0);
    let copy_path = format!("/cache/playback/{}.flac", disposable.0);
    let local = "/data/music/local.flac";
    let cover = "/cache/covers/one.jpg";
    for (kind, key, path) in [
        (CACHE_KIND, pinned.0.to_string(), pin_path.as_str()),
        (CACHE_KIND, disposable.0.to_string(), copy_path.as_str()),
        // A stale or malformed playback row is never authority to delete a user's file.
        (CACHE_KIND, "987654".to_owned(), local),
        ("cover", "cover-one".to_owned(), cover),
    ] {
        kit.files.write(path, vec![1, 2, 3]).await.unwrap();
        repo.cache_touch(kind, &key, path, 3, START).await.unwrap();
    }
    let provider = Arc::new(HttpProvider::new(
        kit.source,
        "https://unused.example",
        audio_format(Codec::Flac),
    ));
    let (_network_tx, network_rx) = watch::channel(Network::Unmetered);
    let offline = kit.offline(provider, network_rx, plain_limits());
    offline.ready().await;
    offline.enqueue(vec![pinned], Quality::Original);
    wait_state(&mut offline.items(), pinned, DownloadState::Done).await;
    // Even a stale snapshot that missed a pin or remembered a different path cannot remove those rows.
    let stale = vec![
        (pinned.0.to_string(), pin_path.clone()),
        (disposable.0.to_string(), "/cache/playback/old.flac".to_owned()),
    ];
    assert!(repo.cache_unpinned(CACHE_KIND, stale).await.unwrap().is_empty());
    // Cancellation after eligibility checks must leave every file discoverable.
    let eligible = vec![(disposable.0.to_string(), copy_path.clone())];
    assert_eq!(
        repo.cache_unpinned(CACHE_KIND, eligible.clone()).await.unwrap(),
        eligible
    );
    assert!(
        repo.cache_entries(CACHE_KIND)
            .await
            .unwrap()
            .iter()
            .any(|row| row.path == copy_path)
    );
    let (tx, playback) = watch::channel(Arc::new(PlaybackSlice {
        status: PlayStatus::Paused,
        version: Some(disposable),
        ..PlaybackSlice::default()
    }));
    assert!(!offline.clear_cache(playback.clone()).await.unwrap());
    assert_eq!(offline.local_path(disposable).as_deref(), Some(copy_path.as_str()));
    tx.send_replace(Arc::default());
    assert!(offline.clear_cache(playback.clone()).await.unwrap());
    assert!(!offline.clear_cache(playback).await.unwrap());
    assert_eq!(offline.cache_limit(), plain_limits().cache_bytes);
    assert_eq!(offline.local_path(pinned).as_deref(), Some(pin_path.as_str()));
    assert_eq!(offline.local_path(disposable), None);
    assert!(kit.files.read(&copy_path).await.is_err());
    for path in [pin_path.as_str(), local, cover] {
        assert_eq!(kit.files.read(path).await.unwrap(), vec![1, 2, 3]);
    }
    let remaining = repo.cache_entries(CACHE_KIND).await.unwrap();
    assert!(remaining.iter().any(|entry| entry.path == pin_path));
    assert!(!remaining.iter().any(|entry| entry.path == copy_path));
    assert_eq!(repo.cache_entries("cover").await.unwrap().len(), 1);
}

#[tokio::test]
async fn metered_network_waits() {
    let kit = Kit::new().await;
    let bytes: Vec<u8> = (0..3_000u32).map(|i| (i % 197) as u8).collect();
    let (_, version_a) = kit
        .add(remote("song-a", "A", "Artist", "Album", Some(1), Codec::Flac, 120_000))
        .await;
    let (_, version_b) = kit
        .add(remote("song-b", "B", "Artist", "Album", Some(2), Codec::Flac, 120_000))
        .await;
    let server = FixtureServer::start(vec![
        Route::new("/song-a", bytes.clone()),
        Route::new("/song-b", bytes.clone()),
    ])
    .await;
    let provider = Arc::new(HttpProvider::new(kit.source, &server.url(), audio_format(Codec::Flac)));
    let (network_tx, network_rx) = watch::channel(Network::Metered);
    let offline = kit.offline(provider.clone(), network_rx.clone(), plain_limits());
    offline.ready().await;
    offline.enqueue(vec![version_a], Quality::Original);
    let mut items = offline.items();
    let queued = wait_state(&mut items, version_a, DownloadState::Queued).await;
    assert_eq!(queued.state, DownloadState::Queued);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(server.requests().is_empty(), "a metered network was used");
    let current = offline.items();
    let state = current
        .borrow()
        .iter()
        .find(|item| item.version == version_a)
        .map(|item| item.state);
    assert_eq!(state, Some(DownloadState::Queued));

    network_tx.send(Network::Unmetered).unwrap();
    let done = wait_state(&mut items, version_a, DownloadState::Done).await;
    assert_eq!(done.bytes_done, bytes.len() as u64);
    assert!(!server.requests().is_empty());
    drop(offline);
    drop(items);
    network_tx.send(Network::Metered).unwrap();

    // The user said downloads may use a metered network.
    let limits = Limits {
        metered_downloads: true,
        ..plain_limits()
    };
    let offline = kit.offline(provider, network_rx, limits);
    offline.ready().await;
    let mut items = offline.items();
    offline.enqueue(vec![version_b], Quality::Original);
    let done = wait_state(&mut items, version_b, DownloadState::Done).await;
    assert_eq!(done.bytes_done, bytes.len() as u64);
    assert!(
        server
            .requests()
            .iter()
            .any(|request| request.target.starts_with("/song-b"))
    );
    drop(network_tx);
}

#[tokio::test]
async fn file_names_are_safe() {
    let kit = Kit::new().await;
    let payload = vec![7u8; 64];
    let long = "長".repeat(200);
    let tracks = [
        ("n1", "A/B:C*D?E\"F<G>H|I.", 100_000u32),
        ("n2", "Same", 110_000),
        ("n3", "Same", 120_000),
        ("n4", long.as_str(), 130_000),
    ];
    let mut routes = Vec::new();
    let mut versions = Vec::new();
    for (item, title, duration_ms) in tracks {
        let (_, version) = kit
            .add(remote(item, title, "CON", "NUL", None, Codec::Flac, duration_ms))
            .await;
        versions.push(version);
        routes.push(Route::new(&format!("/{item}"), payload.clone()));
    }
    let server = FixtureServer::start(routes).await;
    let provider = Arc::new(HttpProvider::new(kit.source, &server.url(), audio_format(Codec::Flac)));
    let (_network_tx, network_rx) = watch::channel(Network::Unmetered);
    let offline = kit.offline(provider, network_rx, plain_limits());
    offline.ready().await;
    offline.enqueue(versions.clone(), Quality::Original);
    let mut items = offline.items();
    for &version in &versions {
        let done = wait_state(&mut items, version, DownloadState::Done).await;
        assert_eq!(done.error, None);
    }
    let paths: Vec<String> = versions
        .iter()
        .map(|&version| offline.local_path(version).expect("local path"))
        .collect();
    let unique: BTreeSet<&str> = paths.iter().map(String::as_str).collect();
    assert_eq!(unique.len(), paths.len(), "two songs share a file name");
    for path in &paths {
        assert!(path.starts_with("/data/downloads/"), "{path}");
        assert!(path.len() <= 180, "path has {} bytes: {path}", path.len());
        assert!(path.ends_with(".flac"), "{path}");
        let parts: Vec<&str> = path.strip_prefix("/data/downloads/").unwrap().split('/').collect();
        assert_eq!(parts.len(), 3, "{path}");
        assert_eq!(parts[0], "_CON");
        assert_eq!(parts[1], "_NUL");
        for part in &parts[..2] {
            assert!(!part.is_empty());
            assert!(!part.ends_with('.') && !part.ends_with(' '), "{part}");
            assert!(!reserved_windows(part), "{part} is reserved on Windows");
        }
        let name = parts[2];
        assert!(!name.is_empty());
        assert!(!name.ends_with('.') && !name.ends_with(' '), "{name}");
        assert!(!reserved_windows(name), "{name} is reserved on Windows");
        assert!(
            !name
                .chars()
                .any(|ch| matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')),
            "{name} holds a forbidden character"
        );
    }
    let names: BTreeSet<&str> = paths.iter().map(|path| path.rsplit('/').next().unwrap()).collect();
    assert!(names.iter().any(|name| *name == "Same.flac"), "{names:?}");
    assert!(names.iter().any(|name| *name == "Same (2).flac"), "{names:?}");
    let long_path = &paths[3];
    let stem = long_path.rsplit('/').next().unwrap().strip_suffix(".flac").unwrap();
    assert!(!stem.is_empty());
    assert!(stem.chars().all(|ch| ch == '長'), "cut inside a character");
    let cut = paths[0].rsplit('/').next().unwrap();
    assert!(cut.starts_with("A_B_C_D_E_F_G_H_I"), "{cut}");
}

fn reserved_windows(component: &str) -> bool {
    let trimmed = component.trim_end_matches([' ', '.']);
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    let stem = stem.trim_end_matches(' ').to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

#[tokio::test]
async fn random_cuts_still_finish() {
    let mut rng = fastrand::Rng::with_seed(0x0013);
    let bytes: Vec<u8> = (0..260u32).map(|i| (i % 173) as u8).collect();
    for round in 0..5 {
        let cut = rng.usize(7..45);
        let kit = Kit::new().await;
        let (_, version) = kit
            .add(remote(
                "song",
                "Title",
                "Artist",
                "Album",
                Some(1),
                Codec::Flac,
                120_000,
            ))
            .await;
        let server = FixtureServer::start(vec![Route::new("/song", bytes.clone()).cut_after(cut)]).await;
        let provider = Arc::new(HttpProvider::new(kit.source, &server.url(), audio_format(Codec::Flac)));
        let (network_tx, network_rx) = watch::channel(Network::Unmetered);
        let offline = kit.offline(provider, network_rx, plain_limits());
        offline.ready().await;
        offline.enqueue(vec![version], Quality::Original);
        let mut items = offline.items();
        let done = wait_state(&mut items, version, DownloadState::Done).await;
        assert_eq!(done.bytes_done, bytes.len() as u64, "round {round} with cut {cut}");
        let path = offline.local_path(version).expect("local path");
        assert_eq!(
            kit.files.read(&path).await.unwrap(),
            bytes,
            "round {round} with cut {cut}"
        );
        drop(network_tx);
    }
}

#[tokio::test]
async fn unreadable_queue_keeps_partial_downloads_for_recovery() {
    let kit = Kit::new().await;
    let (_, version) = kit
        .add(remote("song", "Title", "Artist", "Album", None, Codec::Flac, 120_000))
        .await;
    let part = format!("/data/downloads/.parts/{}.part", version.0);
    kit.files.write(&part, vec![1, 2, 3]).await.unwrap();
    kit.db
        .write("unknown-download-state", move |tx| {
            tx.execute(
                "INSERT INTO downloads(version_id, state, quality, created_at) VALUES (?1, 'unknown', 'original', 0)",
                [version.0],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let provider = Arc::new(HttpProvider::new(
        kit.source,
        "https://example.test",
        audio_format(Codec::Flac),
    ));
    let (_network_tx, network_rx) = watch::channel(Network::Unmetered);
    let offline = kit.offline(provider, network_rx, plain_limits());
    offline.ready().await;
    assert_eq!(kit.files.read(&part).await.unwrap(), [1, 2, 3]);
}

#[tokio::test]
async fn saved_downloads_are_restored_across_metadata_batches() {
    let kit = Kit::new().await;
    let (_, first) = kit
        .add(remote("song", "Title", "Artist", "Album", None, Codec::Flac, 120_000))
        .await;
    kit.db
        .write("saved-downloads", move |tx| {
            tx.execute(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<500)
             INSERT INTO track_versions(track_id,source_id,item,title,duration_ms,meta_json,codec,joined)
             SELECT track_id,source_id,'copy-'||i,'Copy '||i,duration_ms,meta_json,codec,joined
             FROM track_versions CROSS JOIN n WHERE id=?1",
                [first.0],
            )?;
            tx.execute(
                "INSERT INTO downloads(version_id,state,quality,created_at)
            SELECT id,'paused','original',0 FROM track_versions",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let provider = Arc::new(HttpProvider::new(
        kit.source,
        "https://example.test",
        audio_format(Codec::Flac),
    ));
    let (_network_tx, network_rx) = watch::channel(Network::Unmetered);
    let offline = kit.offline(provider, network_rx, plain_limits());
    offline.ready().await;
    let items = offline.items();
    let saved = items.borrow();
    assert_eq!(saved.len(), 501);
    assert!(saved.iter().any(|item| item.version == first && item.title == "Title"));
    assert!(saved.iter().any(|item| item.title == "Copy 500"));
}

#[tokio::test]
async fn failed_cache_promotion_keeps_the_existing_download() {
    failed_replacement(true).await;
}

#[tokio::test]
async fn failed_file_replacement_keeps_the_existing_download() {
    failed_replacement(false).await;
}

async fn failed_replacement(from_cache: bool) {
    let kit = Kit::new().await;
    let (_, version) = kit
        .add(remote("song", "Title", "Artist", "Album", None, Codec::Flac, 120_000))
        .await;
    let old = "/data/downloads/Artist/Album/Title.flac";
    let cached = "/cache/playback/new.flac";
    kit.files.write(old, vec![1, 2, 3]).await.unwrap();

    let media = MediaRepo::new(kit.db.clone());
    media
        .save_download(au_store::media::DownloadRecord {
            version,
            state: DownloadState::Done,
            quality: Quality::Original,
            path: Some(old.into()),
            bytes_done: 3,
            bytes_total: Some(3),
            error: None,
            created_at: START,
        })
        .await
        .unwrap();
    if from_cache {
        kit.files.write(cached, vec![4, 5]).await.unwrap();
        media
            .cache_touch(CACHE_KIND, &version.0.to_string(), cached, 2, START)
            .await
            .unwrap();
    }
    kit.db
        .write("reject-replacement", |tx| {
            tx.execute_batch(
                "CREATE TRIGGER reject_replacement BEFORE UPDATE ON downloads WHEN NEW.state = 'done'
            BEGIN SELECT RAISE(ABORT, 'write failed'); END;",
            )
        })
        .await
        .unwrap();
    let server = FixtureServer::start(vec![Route::new("/song", vec![4, 5])]).await;
    let provider = Arc::new(HttpProvider::new(kit.source, &server.url(), audio_format(Codec::Flac)));
    let (_network_tx, network_rx) = watch::channel(Network::Unmetered);
    let offline = kit.offline(provider, network_rx, plain_limits());
    offline.ready().await;
    let mut items = offline.items();
    offline.enqueue(vec![version], Quality::Kbps128);
    let failed = tokio::time::timeout(
        Duration::from_secs(5),
        wait_state(&mut items, version, DownloadState::Failed),
    )
    .await
    .unwrap();
    if from_cache {
        assert_eq!(failed.bytes_done, 3);
    } else {
        assert_eq!(failed.bytes_done, 0);
        assert_eq!(kit.files.paths(), [old]);
    }
    assert_eq!(offline.local_path(version).as_deref(), Some(old));
    assert_eq!(kit.files.read(old).await.unwrap(), [1, 2, 3]);
    assert_eq!(
        media.download(version).await.unwrap().unwrap().path.as_deref(),
        Some(old)
    );
}

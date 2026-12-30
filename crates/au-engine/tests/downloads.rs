//! Downloads and the playback cache through the public engine.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use au_contracts::audio::{AudioEvent, PlayItem};
use au_contracts::engine::{
    AlbumFilter, AlbumSort, AlbumSortKey, DownloadIntent, DownloadState, DownloadsSlice, EngineApi, Intent, PlayStatus,
    PlayTarget, PlaylistIntent, Quality, QueueIntent, SettingKey, SettingsIntent, Start,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, VersionId};
use au_contracts::lyrics::{LyricsFormat, LyricsOrigin};
use au_contracts::model::{AudioFormat, Codec, ReplayGain};
use au_contracts::platform::{Battery, Dirs, Files, Network, Platform, Private, SecretStore};
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, RemoteTrack, ScanSink, SourceConfig, SourceKind, StreamRequest, StreamSource,
    SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};
use au_engine::spine::{Event, Part};
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_library::matching::key_track;
use au_library::offline::CACHE_KIND;
use au_platform::paths::DiskFiles;
use au_platform::runtime::TokioRuntime;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::media::{DownloadRecord, MediaRepo, StoredLyrics, WordLine};
use au_store::playlists::{NewPlaylist, PlaylistRepo};
use au_store::sources::SourceRepo;
use au_testkit::audio_files::fixture;
use au_testkit::{AudioCall, FakeAudio, FakeFiles, FakePlatform, FixtureServer, Route, START};

const COVER_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49,
    0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d,
    0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn flac() -> AudioFormat {
    AudioFormat {
        codec: Codec::Flac,
        sample_rate_hz: Some(44_100),
        bit_depth: Some(16),
        channels: Some(2),
        bitrate_kbps: None,
    }
}

fn song(item: &str, title: &str, artist: &str, album: &str, track_no: u16) -> RemoteTrack {
    RemoteTrack {
        item: item.to_owned(),
        title: title.to_owned(),
        artists: vec![artist.to_owned()],
        album: Some(album.to_owned()),
        album_artist: Some(artist.to_owned()),
        disc_no: Some(1),
        track_no: Some(track_no),
        year: Some(2024),
        genres: vec!["Electronic".to_owned()],
        duration_ms: 180_000,
        format: flac(),
        size_bytes: Some(4_000),
        path: None,
        cover_key: None,
        mbid_recording: None,
        mbid_album: None,
        gain: ReplayGain::default(),
        liked: Some(false),
        rating: Some(0),
        play_count: Some(0),
        last_played_at: None,
        added_at: Some(START),
        modified_at: Some(START),
        compilation: Some(false),
    }
}

fn bytes(seed: u8) -> Vec<u8> {
    (0..2_500u32).map(|index| (index as u8).wrapping_add(seed)).collect()
}

fn source_config(kind: SourceKind, name: &str) -> SourceConfig {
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

async fn open_db(rt: Arc<dyn Runtime>) -> Db {
    Db::open(
        DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        },
        rt,
    )
    .await
    .expect("open database")
}

async fn add_source(db: &Db, kind: SourceKind, name: &str) -> SourceId {
    SourceRepo::new(db.clone())
        .add(source_config(kind, name), START)
        .await
        .expect("add source")
}

async fn seed(db: &Db, source: SourceId, tracks: Vec<RemoteTrack>) -> Vec<(TrackId, VersionId)> {
    let keyed = tracks.iter().map(|track| key_track(source, track, None)).collect();
    LibraryRepo::new(db.clone())
        .upsert(source, keyed)
        .await
        .expect("seed tracks");
    let items: Vec<String> = tracks.iter().map(|track| track.item.clone()).collect();
    let ids = LibraryRepo::new(db.clone())
        .item_tracks(source, items)
        .await
        .expect("item ids");
    let mut out = Vec::with_capacity(ids.len());
    for (id, track) in ids.into_iter().zip(&tracks) {
        let full = LibraryRepo::new(db.clone()).track(id).await.expect("seeded track");
        let version = full
            .versions
            .iter()
            .find(|version| version.source == source && version.item == track.item)
            .expect("seeded version")
            .id;
        out.push((id, version));
    }
    out
}

struct Provider {
    source: SourceId,
    base: String,
    format: AudioFormat,
    cover: Option<Vec<u8>>,
    calls: Mutex<Vec<(String, Option<u32>)>>,
    search_hits: Vec<RemoteTrack>,
}

impl Provider {
    fn new(source: SourceId, base: &str, format: AudioFormat) -> Self {
        Self {
            source,
            base: base.to_owned(),
            format,
            cover: None,
            calls: Mutex::new(Vec::new()),
            search_hits: Vec::new(),
        }
    }

    fn with_cover(mut self, cover: &[u8]) -> Self {
        self.cover = Some(cover.to_vec());
        self
    }

    fn total_resolves(&self) -> usize {
        lock(&self.calls).len()
    }

    fn calls_for(&self, item: &str) -> Vec<Option<u32>> {
        lock(&self.calls)
            .iter()
            .filter(|(named, _)| named.as_str() == item)
            .map(|(_, quality)| *quality)
            .collect()
    }
}

fn not_used<'a, T: 'a>() -> BoxFut<'a, Result<T, CoreError>> {
    Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "not used")) })
}

impl MediaProvider for Provider {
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
        not_used()
    }

    fn scan<'a>(&'a self, _: Option<SyncCursor>, _: &'a mut dyn ScanSink) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        not_used()
    }

    fn search<'a>(&'a self, query: &'a str, _: u32) -> BoxFut<'a, Result<Vec<RemoteTrack>, CoreError>> {
        assert_eq!(query, "Alpha Test Artist");
        Box::pin(async { Ok(self.search_hits.clone()) })
    }

    fn resolve<'a>(&'a self, item: &'a str, request: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        lock(&self.calls).push((item.to_owned(), request.max_kbps));
        let url = format!("{}/{item}", self.base);
        let format = self.format;
        Box::pin(async move {
            Ok(StreamSource::Http {
                url: Private::new(url),
                headers: Vec::new(),
                supports_range: true,
                content_length: None,
                expires_at: None,
                format,
            })
        })
    }

    fn cover<'a>(&'a self, _: &'a str, _: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        let cover = self.cover.clone();
        Box::pin(async move { cover.ok_or_else(|| CoreError::new(ErrorCode::Unsupported, "no cover")) })
    }
}

struct Kit {
    rt: Arc<dyn Runtime>,
    db: Db,
    files: Arc<FakeFiles>,
    platform: Arc<FakePlatform>,
    audio: Arc<FakeAudio>,
}

impl Kit {
    async fn new() -> Self {
        let rt: Arc<dyn Runtime> = TokioRuntime::new().expect("runtime");
        let db = open_db(rt.clone()).await;
        Self {
            platform: FakePlatform::new(),
            files: FakeFiles::new(),
            audio: FakeAudio::new(rt.clone()),
            rt,
            db,
        }
    }

    fn engine(&self, providers: Vec<Arc<dyn MediaProvider>>) -> Engine {
        let net = au_net::http::Net::new(au_net::http::NetConfig::default(), self.rt.clone());
        let engine = EngineBuilder {
            rt: self.rt.clone(),
            platform: self.platform.clone(),
            files: self.files.clone(),
            db: Some(self.db.clone()),
            net: Some(net),
            audio: self.audio.clone(),
            factories: ProviderFactories::new(),
            hooks: Hooks::default(),
        }
        .build();
        for provider in providers {
            engine.cx(Part::Downloads).providers.put(provider);
        }
        engine
    }
}

async fn wait_slice(engine: &Engine, what: &str, mut check: impl FnMut(&DownloadsSlice) -> bool) -> DownloadsSlice {
    let mut rx = engine.slices().downloads.clone();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let current = rx.borrow_and_update().clone();
            if check(&current) {
                return current.as_ref().clone();
            }
            assert!(
                rx.changed().await.is_ok(),
                "the downloads slice stopped changing while waiting for {what}"
            );
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
}

async fn wait_state(engine: &Engine, version: VersionId, want: DownloadState) -> DownloadsSlice {
    let what = format!("version {} to be {want:?}", version.0);
    wait_slice(engine, &what, |slice| {
        match slice.items.iter().find(|item| item.version == version) {
            Some(item) if item.state == want => true,
            Some(item) if item.state == DownloadState::Failed && want != DownloadState::Failed => {
                panic!("download {} failed: {:?}", version.0, item.error);
            }
            Some(item) if item.state == DownloadState::Paused && want != DownloadState::Paused => {
                panic!("download {} paused: {:?}", version.0, item.error);
            }
            _ => false,
        }
    })
    .await
}

async fn wait_playing_after(engine: &Engine, loads_before: usize, audio: &FakeAudio, version: VersionId) -> PlayItem {
    let mut playback = engine.slices().playback.clone();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let mut count = 0usize;
            let mut last = None;
            for call in audio.calls() {
                if let AudioCall::Load { item, .. } = call {
                    count += 1;
                    last = Some(item);
                }
            }
            let slice = playback.borrow_and_update().clone();
            if count > loads_before
                && slice.status == PlayStatus::Playing
                && slice.version == Some(version)
                && let Some(item) = last
            {
                return item;
            }
            assert!(playback.changed().await.is_ok(), "the playback slice stopped changing");
        }
    })
    .await
    .expect("the song to play")
}

fn loads(audio: &FakeAudio) -> usize {
    audio
        .calls()
        .into_iter()
        .filter(|call| matches!(call, AudioCall::Load { .. }))
        .count()
}

#[tokio::test]
async fn album_expands_and_skips_present() {
    let kit = Kit::new().await;
    let source = add_source(&kit.db, SourceKind::Subsonic, "Server").await;
    let seeded = seed(
        &kit.db,
        source,
        vec![
            song("a", "Alpha", "Test Artist", "Made Up Album", 1),
            song("b", "Beta", "Test Artist", "Made Up Album", 2),
            song("c", "Gamma", "Test Artist", "Made Up Album", 3),
        ],
    )
    .await;
    let server = FixtureServer::start(vec![
        Route::new("/a", bytes(1)),
        Route::new("/b", bytes(2)),
        Route::new("/c", bytes(3)),
        Route::new("/d", bytes(4)),
    ])
    .await;
    let provider = Arc::new(Provider::new(source, &server.url(), flac()));
    let media: Arc<dyn MediaProvider> = provider.clone();
    let engine = kit.engine(vec![media]);
    engine.ready().await;
    let album = LibraryRepo::new(kit.db.clone())
        .albums(
            AlbumFilter::All,
            AlbumSort {
                by: AlbumSortKey::Title,
                descending: false,
            },
            0,
            10,
        )
        .await
        .expect("albums")
        .items
        .into_iter()
        .find(|album| album.title == "Made Up Album")
        .expect("the seeded album")
        .id;

    // The first song is already there at original quality.
    engine.dispatch(Intent::Download(DownloadIntent::Add {
        what: PlayTarget::Tracks(vec![seeded[0].0]),
        quality: Quality::Original,
    }));
    wait_state(&engine, seeded[0].1, DownloadState::Done).await;
    assert_eq!(provider.calls_for("a"), vec![None::<u32>]);

    // Adding the album downloads the others, but leaves the present one alone even at another quality.
    engine.dispatch(Intent::Download(DownloadIntent::Add {
        what: PlayTarget::Album(album),
        quality: Quality::Kbps128,
    }));
    wait_state(&engine, seeded[1].1, DownloadState::Done).await;
    wait_state(&engine, seeded[2].1, DownloadState::Done).await;
    assert_eq!(
        provider.calls_for("a"),
        vec![None::<u32>],
        "the present song was fetched again"
    );
    assert_eq!(provider.calls_for("b"), vec![Some(128)]);
    assert_eq!(provider.calls_for("c"), vec![Some(128)]);

    // The wish stays: a song that appears on the album after a scan is downloaded too.
    let added = seed(
        &kit.db,
        source,
        vec![song("d", "Delta", "Test Artist", "Made Up Album", 4)],
    )
    .await;
    engine.cx(Part::Downloads).emit(Event::ScanFinished { source });
    wait_state(&engine, added[0].1, DownloadState::Done).await;
    assert_eq!(provider.calls_for("d"), vec![Some(128)]);
    let slice = wait_slice(&engine, "all four songs in the album", |slice| {
        slice.items.len() == 4 && slice.items.iter().all(|item| item.state == DownloadState::Done)
    })
    .await;
    assert_eq!(slice.items.len(), 4);
    engine.shutdown().await;
}

#[tokio::test]
async fn deleted_album_song_stays_deleted() {
    let kit = Kit::new().await;
    let source = add_source(&kit.db, SourceKind::Subsonic, "Server").await;
    let seeded = seed(
        &kit.db,
        source,
        vec![
            song("a", "Alpha", "Test Artist", "Made Up Album", 1),
            song("b", "Beta", "Test Artist", "Made Up Album", 2),
            song("c", "Gamma", "Test Artist", "Made Up Album", 3),
        ],
    )
    .await;
    let server = FixtureServer::start(vec![
        Route::new("/a", bytes(1)),
        Route::new("/b", bytes(2)),
        Route::new("/c", bytes(3)),
        Route::new("/d", bytes(4)),
        Route::new("/e", bytes(5)),
    ])
    .await;
    let provider = Arc::new(Provider::new(source, &server.url(), flac()));
    let media: Arc<dyn MediaProvider> = provider.clone();
    let engine = kit.engine(vec![media]);
    engine.ready().await;
    let album = LibraryRepo::new(kit.db.clone())
        .albums(
            AlbumFilter::All,
            AlbumSort {
                by: AlbumSortKey::Title,
                descending: false,
            },
            0,
            10,
        )
        .await
        .expect("albums")
        .items
        .into_iter()
        .find(|album| album.title == "Made Up Album")
        .expect("the seeded album")
        .id;

    engine.dispatch(Intent::Download(DownloadIntent::Add {
        what: PlayTarget::Album(album),
        quality: Quality::Kbps128,
    }));
    for seeded_song in &seeded {
        wait_state(&engine, seeded_song.1, DownloadState::Done).await;
    }
    assert_eq!(provider.calls_for("a"), vec![Some(128)]);
    assert_eq!(provider.calls_for("b"), vec![Some(128)]);
    assert_eq!(provider.calls_for("c"), vec![Some(128)]);

    // Deleting a downloaded song of the wished album leaves that song out on later syncs.
    engine.dispatch(Intent::Download(DownloadIntent::Cancel { version: seeded[1].1 }));
    wait_slice(&engine, "the deleted song to leave the downloads", |slice| {
        slice.items.iter().all(|item| item.version != seeded[1].1)
    })
    .await;
    engine.dispatch(Intent::Download(DownloadIntent::Remove {
        what: PlayTarget::Tracks(vec![seeded[2].0]),
    }));
    wait_slice(&engine, "the removed track to leave the downloads", |slice| {
        slice.items.iter().all(|item| item.version != seeded[2].1)
    })
    .await;
    let added = seed(
        &kit.db,
        source,
        vec![song("d", "Delta", "Test Artist", "Made Up Album", 4)],
    )
    .await;
    engine.cx(Part::Downloads).emit(Event::ScanFinished { source });
    let slice = wait_state(&engine, added[0].1, DownloadState::Done).await;
    assert_eq!(provider.calls_for("d"), vec![Some(128)]);
    assert_eq!(
        provider.calls_for("b"),
        vec![Some(128)],
        "a deleted song must not be fetched by a later scan"
    );
    assert!(slice.items.iter().all(|item| item.version != seeded[1].1));
    engine.shutdown().await;

    // The song is still left out after a restart, and taking the album again brings it back.
    let media: Arc<dyn MediaProvider> = provider.clone();
    let engine = kit.engine(vec![media]);
    engine.ready().await;
    let added = seed(
        &kit.db,
        source,
        vec![song("e", "Epsilon", "Test Artist", "Made Up Album", 5)],
    )
    .await;
    engine.cx(Part::Downloads).emit(Event::ScanFinished { source });
    let slice = wait_state(&engine, added[0].1, DownloadState::Done).await;
    assert_eq!(provider.calls_for("e"), vec![Some(128)]);
    assert_eq!(provider.calls_for("c"), vec![Some(128)]);
    assert!(slice.items.iter().all(|item| item.version != seeded[2].1));
    assert_eq!(
        provider.calls_for("b"),
        vec![Some(128)],
        "a deleted song must not be fetched after a restart"
    );
    assert!(slice.items.iter().all(|item| item.version != seeded[1].1));

    engine.dispatch(Intent::Download(DownloadIntent::Add {
        what: PlayTarget::Album(album),
        quality: Quality::Kbps128,
    }));
    let slice = wait_state(&engine, seeded[1].1, DownloadState::Done).await;
    wait_state(&engine, seeded[2].1, DownloadState::Done).await;
    assert_eq!(provider.calls_for("c"), vec![Some(128), Some(128)]);
    assert_eq!(provider.calls_for("b"), vec![Some(128), Some(128)]);
    assert!(slice.items.iter().any(|item| item.version == seeded[1].1));
    engine.shutdown().await;
}

#[tokio::test]
async fn cancel_names_the_version() {
    let kit = Kit::new().await;
    let source_a = add_source(&kit.db, SourceKind::Subsonic, "A").await;
    let source_b = add_source(&kit.db, SourceKind::Subsonic, "B").await;
    let first = seed(
        &kit.db,
        source_a,
        vec![song("song-a", "Same Song", "Test Artist", "Made Up Album", 1)],
    )
    .await;
    let second = seed(
        &kit.db,
        source_b,
        vec![song("song-b", "Same Song", "Test Artist", "Made Up Album", 1)],
    )
    .await;
    assert_eq!(first[0].0, second[0].0, "two versions of one song");
    let (track, version_done) = first[0];
    let version_paused = second[0].1;
    let full = LibraryRepo::new(kit.db.clone()).track(track).await.expect("track");
    assert_eq!(full.versions.len(), 2);

    let path = "/data/downloads/Test Artist/Made Up Album/01 Same Song.flac";
    kit.files.write(path, vec![1, 2, 3]).await.expect("finished file");
    let media = MediaRepo::new(kit.db.clone());
    media
        .save_download(DownloadRecord {
            version: version_done,
            state: DownloadState::Done,
            quality: Quality::Original,
            path: Some(path.to_owned()),
            bytes_done: 3,
            bytes_total: Some(3),
            error: None,
            created_at: 1,
        })
        .await
        .expect("save finished download");
    media
        .save_download(DownloadRecord {
            version: version_paused,
            state: DownloadState::Paused,
            quality: Quality::Original,
            path: None,
            bytes_done: 0,
            bytes_total: None,
            error: None,
            created_at: 2,
        })
        .await
        .expect("save paused download");

    let engine = kit.engine(Vec::new());
    engine.ready().await;
    wait_slice(&engine, "both downloads", |slice| {
        slice.items.len() == 2 && slice.items.iter().any(|item| item.version == version_paused)
    })
    .await;

    engine.dispatch(Intent::Download(DownloadIntent::Cancel { version: version_done }));
    wait_slice(&engine, "the finished version to be cancelled", |slice| {
        !slice.items.iter().any(|item| item.version == version_done) && slice.items.len() == 1
    })
    .await;
    assert!(kit.files.read(path).await.is_err(), "the finished file stayed behind");
    assert!(media.download(version_done).await.expect("download row").is_none());
    assert!(
        media.download(version_paused).await.expect("download row").is_some(),
        "cancelling one version must not cancel the other"
    );

    engine.dispatch(Intent::Download(DownloadIntent::Cancel {
        version: version_paused,
    }));
    wait_slice(&engine, "the other version to be cancelled", |slice| {
        slice.items.is_empty()
    })
    .await;
    assert!(media.download(version_paused).await.expect("download row").is_none());
    engine.shutdown().await;
}

#[tokio::test]
async fn playlist_sync_leaves_failed_downloads_for_retry() {
    let kit = Kit::new().await;
    let source = add_source(&kit.db, SourceKind::Subsonic, "Server").await;
    let seeded = seed(
        &kit.db,
        source,
        vec![
            song("a", "Alpha", "Test Artist", "Album One", 1),
            song("b", "Beta", "Test Artist", "Album One", 2),
        ],
    )
    .await;
    let playlists = PlaylistRepo::new(kit.db.clone());
    let playlist = playlists.create(NewPlaylist::manual("Keep"), 0).await.unwrap();
    playlists.insert_at(playlist, 0, seeded[0].0, 0).await.unwrap();
    let unavailable = FixtureServer::start(vec![Route::new("/a", Vec::new()).status(404)]).await;
    let engine = kit.engine(vec![Arc::new(Provider::new(source, &unavailable.url(), flac()))]);
    engine.ready().await;
    engine.dispatch(Intent::Download(DownloadIntent::Add {
        what: PlayTarget::Playlist(playlist),
        quality: Quality::Original,
    }));
    wait_state(&engine, seeded[0].1, DownloadState::Failed).await;
    engine.shutdown().await;

    playlists.insert_at(playlist, 1, seeded[1].0, 1).await.unwrap();
    let server = FixtureServer::start(vec![Route::new("/a", bytes(1)), Route::new("/b", bytes(2))]).await;
    let provider = Arc::new(Provider::new(source, &server.url(), flac()));
    let engine = kit.engine(vec![provider.clone()]);
    engine.ready().await;
    let slice = wait_state(&engine, seeded[1].1, DownloadState::Done).await;
    assert!(
        slice
            .items
            .iter()
            .any(|item| { item.version == seeded[0].1 && item.state == DownloadState::Failed && item.error.is_some() })
    );
    assert!(provider.calls_for("a").is_empty());

    engine.dispatch(Intent::Download(DownloadIntent::Add {
        what: PlayTarget::Tracks(vec![seeded[0].0]),
        quality: Quality::Original,
    }));
    let slice = wait_slice(&engine, "the explicit retry to finish", |slice| {
        slice
            .items
            .iter()
            .any(|item| item.version == seeded[0].1 && item.state == DownloadState::Done)
    })
    .await;
    assert_eq!(provider.calls_for("a"), vec![None]);
    assert!(slice.items.iter().all(|item| item.error.is_none()));
    engine.shutdown().await;
}

#[tokio::test]
async fn playlist_keeps_itself_downloaded() {
    let kit = Kit::new().await;
    let source = add_source(&kit.db, SourceKind::Subsonic, "Server").await;
    let seeded = seed(
        &kit.db,
        source,
        vec![
            song("a", "Alpha", "Test Artist", "Album One", 1),
            song("b", "Beta", "Test Artist", "Album One", 2),
            song("c", "Gamma", "Test Artist", "Album One", 3),
        ],
    )
    .await;
    let server = FixtureServer::start(vec![
        Route::new("/a", bytes(1)),
        Route::new("/b", bytes(2)),
        Route::new("/c", bytes(3)),
    ])
    .await;
    let provider = Arc::new(Provider::new(source, &server.url(), flac()));
    let playlists = PlaylistRepo::new(kit.db.clone());
    let playlist = playlists
        .create(NewPlaylist::manual("Keep"), 0)
        .await
        .expect("create playlist");
    playlists
        .insert_at(playlist, 0, seeded[0].0, 0)
        .await
        .expect("seed playlist");
    let media: Arc<dyn MediaProvider> = provider.clone();
    let engine = kit.engine(vec![media]);
    engine.ready().await;

    engine.dispatch(Intent::Download(DownloadIntent::Add {
        what: PlayTarget::Playlist(playlist),
        quality: Quality::Original,
    }));
    wait_state(&engine, seeded[0].1, DownloadState::Done).await;

    // An edit of the playlist downloads what came in.
    engine.dispatch(Intent::Playlist(PlaylistIntent::Add {
        id: playlist,
        what: PlayTarget::Tracks(vec![seeded[1].0]),
    }));
    wait_state(&engine, seeded[1].1, DownloadState::Done).await;
    assert_eq!(provider.calls_for("b").len(), 1);

    // A finished scan finds another new song in the downloaded playlist.
    playlists
        .insert_at(playlist, 2, seeded[2].0, 1)
        .await
        .expect("add after scan");
    engine.cx(Part::Downloads).emit(Event::ScanFinished { source });
    wait_state(&engine, seeded[2].1, DownloadState::Done).await;
    assert_eq!(provider.calls_for("c").len(), 1);
    let items: Vec<TrackId> = playlists
        .items(playlist, 0, 10)
        .await
        .expect("playlist items")
        .items
        .into_iter()
        .map(|item| item.track)
        .collect();
    assert_eq!(items, vec![seeded[0].0, seeded[1].0, seeded[2].0]);
    engine.shutdown().await;
}

async fn wait_tags(engine: &Engine, version: VersionId, title: &str) -> (String, au_meta::read::FileMeta) {
    let path = loop {
        if let Some(StreamSource::File { path }) = engine.cx(Part::Downloads).local(version).await {
            break path;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(meta) = au_meta::read::read_file(Path::new(&path))
            && meta.track.title == title
            && meta.embedded_cover
            && !meta.embedded_lyrics.is_empty()
        {
            return (path, meta);
        }
        assert!(
            Instant::now() < deadline,
            "the finished download did not get its tags, cover and lyrics"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

struct TempPlatform {
    inner: Arc<FakePlatform>,
    dirs: Dirs,
}

impl Platform for TempPlatform {
    fn dirs(&self) -> Dirs {
        self.dirs.clone()
    }

    fn device_name(&self) -> String {
        self.inner.device_name()
    }

    fn secrets(&self) -> Arc<dyn SecretStore> {
        self.inner.secrets()
    }

    fn network(&self) -> tokio::sync::watch::Receiver<Network> {
        self.inner.network()
    }

    fn battery(&self) -> tokio::sync::watch::Receiver<Option<Battery>> {
        self.inner.battery()
    }

    fn utc_offset_min(&self, at: i64) -> i32 {
        self.inner.utc_offset_min(at)
    }

    fn warnings(&self) -> tokio::sync::watch::Receiver<Vec<au_contracts::engine::SystemWarning>> {
        self.inner.warnings()
    }

    fn read_chosen<'a>(&'a self, path: &'a str, max_bytes: u64) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        self.inner.read_chosen(path, max_bytes)
    }
}

#[tokio::test]
async fn finished_file_gets_tags_cover_lyrics() {
    let rt: Arc<dyn Runtime> = TokioRuntime::new().expect("runtime");
    let db = open_db(rt.clone()).await;
    let source = add_source(&db, SourceKind::Subsonic, "Server").await;
    let dir = tempfile::tempdir().expect("temporary profile");
    let dirs = Dirs {
        data: dir.path().join("data").to_string_lossy().into_owned(),
        cache: dir.path().join("cache").to_string_lossy().into_owned(),
        logs: dir.path().join("logs").to_string_lossy().into_owned(),
    };
    let inner = FakePlatform::new();
    let platform: Arc<dyn Platform> = Arc::new(TempPlatform {
        inner: inner.clone(),
        dirs: dirs.clone(),
    });
    let files: Arc<dyn Files> = Arc::new(DiskFiles::new(dirs));

    let mut track = song("song", "Made Up Song", "Test Artist", "Made Up Album", 2);
    track.cover_key = Some("cover-key".to_owned());
    let seeded = seed(&db, source, vec![track]).await;
    let (track_id, version) = seeded[0];
    MediaRepo::new(db.clone())
        .save_lyrics(StoredLyrics {
            track: track_id,
            origin: LyricsOrigin::Lrclib,
            lang: Some("en".to_owned()),
            format: LyricsFormat::Lrc,
            body: "[00:01.00]made up line".to_owned(),
            lines: vec![WordLine {
                start_ms: Some(1_000),
                text: "made up line".to_owned(),
            }],
            chosen: true,
            offset_ms: 0,
            fetched_at: START,
        })
        .await
        .expect("save lyrics");

    let audio_bytes = std::fs::read(fixture("sine-1.flac")).expect("fixture audio");
    let server = FixtureServer::start(vec![Route::new("/song", audio_bytes)]).await;
    let provider = Arc::new(Provider::new(source, &server.url(), flac()).with_cover(COVER_PNG));
    let engine = EngineBuilder {
        rt: rt.clone(),
        platform: platform.clone(),
        files: files.clone(),
        db: Some(db.clone()),
        net: Some(au_net::http::Net::new(au_net::http::NetConfig::default(), rt.clone())),
        audio: FakeAudio::new(rt.clone()),
        factories: ProviderFactories::new(),
        hooks: Hooks::default(),
    }
    .build();
    engine.cx(Part::Downloads).providers.put(provider);
    engine.ready().await;

    engine.dispatch(Intent::Download(DownloadIntent::Add {
        what: PlayTarget::Tracks(vec![track_id]),
        quality: Quality::Original,
    }));
    wait_state(&engine, version, DownloadState::Done).await;
    let (path, meta) = wait_tags(&engine, version, "Made Up Song").await;
    assert_eq!(meta.track.artists, vec!["Test Artist".to_owned()]);
    assert_eq!(meta.track.album_artist.as_deref(), Some("Test Artist"));
    assert_eq!(meta.track.album.as_deref(), Some("Made Up Album"));
    assert_eq!(meta.track.disc_no, Some(1));
    assert_eq!(meta.track.track_no, Some(2));
    assert_eq!(meta.track.year, Some(2024));
    assert!(meta.track.genres.iter().any(|genre| genre.as_str() == "Electronic"));
    assert_eq!(meta.embedded_lyrics[0].body, "[00:01.00]made up line");
    let cover = au_meta::cover::read_cover(Path::new(&path))
        .expect("read cover")
        .expect("embedded cover");
    assert_eq!(cover.mime, "image/jpeg");
    assert!(cover.data.starts_with(&[0xFF, 0xD8]));
    engine.shutdown().await;
}

#[tokio::test]
async fn slice_updates_at_most_twice_a_second() {
    let kit = Kit::new().await;
    let engine = kit.engine(Vec::new());
    engine.ready().await;

    let mut rx = engine.slices().downloads.clone();
    let _ = rx.borrow_and_update();
    let mut updates: Vec<(Instant, u64)> = Vec::new();
    let mut ticker = tokio::time::interval(Duration::from_millis(25));
    let end = Instant::now() + Duration::from_millis(1_200);
    let mut value = 1_000u64;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if Instant::now() >= end && updates.last().is_some_and(|(_, limit)| *limit == value) {
                break;
            }
            tokio::select! {
                _ = ticker.tick(), if Instant::now() < end => {
                    value += 1;
                    engine.dispatch(Intent::Download(DownloadIntent::SetCacheLimit { bytes: value }));
                }
                result = rx.changed() => {
                    assert!(result.is_ok(), "the downloads slice stopped changing");
                    let at = Instant::now();
                    let slice = rx.borrow_and_update().clone();
                    updates.push((at, slice.cache_limit));
                }
            }
        }
    })
    .await
    .expect("the last cache limit to arrive");

    assert!(updates.len() >= 2, "the slice never changed: {updates:?}");
    for pair in updates.windows(2) {
        let spacing = pair[1].0.duration_since(pair[0].0);
        assert!(
            spacing >= Duration::from_millis(480),
            "the slice updated more than twice a second: {spacing:?} between {:?}",
            pair
        );
    }
    assert_eq!(updates.last().expect("an update").1, value);
    assert!(updates.len() <= 5, "too many updates in 1.2 seconds: {updates:?}");
    engine.shutdown().await;
}

#[tokio::test]
async fn downloaded_or_cached_plays_without_a_request() {
    let kit = Kit::new().await;
    let source = add_source(&kit.db, SourceKind::Subsonic, "Server").await;
    let seeded = seed(
        &kit.db,
        source,
        vec![
            song("a", "Alpha", "Test Artist", "Album One", 1),
            song("b", "Beta", "Test Artist", "Album One", 2),
        ],
    )
    .await;
    let server = FixtureServer::start(vec![Route::new("/a", bytes(1)), Route::new("/b", bytes(2))]).await;
    let provider = Arc::new(Provider::new(source, &server.url(), flac()));
    let media: Arc<dyn MediaProvider> = provider.clone();
    let engine = kit.engine(vec![media]);
    engine.ready().await;

    engine.dispatch(Intent::Download(DownloadIntent::Add {
        what: PlayTarget::Tracks(vec![seeded[0].0]),
        quality: Quality::Original,
    }));
    wait_state(&engine, seeded[0].1, DownloadState::Done).await;
    assert_eq!(provider.total_resolves(), 1);
    let local = engine
        .cx(Part::Downloads)
        .local(seeded[0].1)
        .await
        .expect("downloaded local path");

    // Isolate the requested songs from the unrelated random autoplay preload.
    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::PlaybackAutoplay,
        value: false.into(),
    }));
    let mut settings = engine.slices().settings.clone();
    tokio::time::timeout(Duration::from_secs(5), settings.wait_for(|s| !s.autoplay()))
        .await
        .unwrap()
        .unwrap();
    // A finished download plays without asking the source.
    let before = loads(&kit.audio);
    engine.dispatch(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Tracks(vec![seeded[0].0]),
        start: Start::First,
        shuffle: None,
    }));
    let loaded = wait_playing_after(&engine, before, &kit.audio, seeded[0].1).await;
    assert_eq!(provider.total_resolves(), 1, "the downloaded song asked its source");
    assert_eq!(loaded.source, local);

    // A played stream is kept for the next time.
    let before_b = provider.total_resolves();
    let before = loads(&kit.audio);
    engine.dispatch(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Tracks(vec![seeded[1].0]),
        start: Start::First,
        shuffle: None,
    }));
    let played = wait_playing_after(&engine, before, &kit.audio, seeded[1].1).await;
    assert_eq!(provider.total_resolves(), before_b + 1);
    assert_eq!(engine.slices().playback.borrow().version, Some(seeded[1].1));
    let stream = vec![7u8; 900];
    kit.files
        .write("/data/stream-b", stream.clone())
        .await
        .expect("stream file");
    kit.audio.emit(AudioEvent::Stored {
        token: played.token,
        path: "/data/stream-b".to_owned(),
    });
    let cached = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(StreamSource::File { path }) = engine.cx(Part::Downloads).local(seeded[1].1).await
                && path.starts_with("/cache/playback/")
            {
                return path;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the played stream to be cached");
    assert_eq!(kit.files.read(&cached).await.expect("cached bytes"), stream);

    let before = loads(&kit.audio);
    engine.dispatch(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Tracks(vec![seeded[1].0]),
        start: Start::First,
        shuffle: None,
    }));
    let replayed = wait_playing_after(&engine, before, &kit.audio, seeded[1].1).await;
    assert_eq!(
        provider.total_resolves(),
        before_b + 1,
        "the cached song asked its source again"
    );
    assert_eq!(replayed.source, StreamSource::File { path: cached });
    engine.shutdown().await;
}

#[tokio::test]
async fn clear_playback_cache_keeps_the_playing_file_and_the_configured_limit() {
    let kit = Kit::new().await;
    let source = add_source(&kit.db, SourceKind::Subsonic, "Server").await;
    let seeded = seed(
        &kit.db,
        source,
        vec![
            song("a", "Alpha", "Test Artist", "Album", 1),
            song("b", "Beta", "Test Artist", "Album", 2),
        ],
    )
    .await;
    let repo = MediaRepo::new(kit.db.clone());
    for (_, version) in &seeded {
        let path = format!("/cache/playback/{}.flac", version.0);
        kit.files.write(&path, vec![5; 900]).await.unwrap();
        repo.cache_touch(CACHE_KIND, &version.0.to_string(), &path, 900, START)
            .await
            .unwrap();
    }
    let provider = Arc::new(Provider::new(source, "https://unused.example", flac()));
    let engine = kit.engine(vec![provider]);
    engine.ready().await;
    let limit = 512 << 20;
    engine.dispatch(Intent::Download(DownloadIntent::SetCacheLimit { bytes: limit }));
    wait_slice(&engine, "the configured cache", |slice| {
        slice.cache_limit == limit && slice.cache_bytes == 1800
    })
    .await;
    // Keep the other file inside the playback window until the manual clear.
    engine.dispatch(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Tracks(vec![seeded[0].0, seeded[1].0]),
        start: Start::First,
        shuffle: None,
    }));
    let playing = wait_playing_after(&engine, 0, &kit.audio, seeded[0].1).await;
    for key in ["downloads.cache-cleared", "downloads.cache-empty"] {
        engine.dispatch(Intent::Download(DownloadIntent::ClearPlaybackCache));
        let notice = tokio::time::timeout(Duration::from_secs(10), engine.next_notice())
            .await
            .unwrap();
        assert_eq!(notice.key, key);
    }
    let after = wait_slice(&engine, "only the playing file", |slice| slice.cache_bytes == 900).await;
    assert_eq!(after.cache_limit, limit);
    assert_eq!(engine.slices().settings.borrow().cache_limit_bytes(), limit);
    let entries = repo.cache_entries(CACHE_KIND).await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].key, seeded[0].1.0.to_string());
    assert_eq!(kit.files.read(&entries[0].path).await.unwrap(), vec![5; 900]);
    assert_eq!(
        playing.source,
        StreamSource::File {
            path: entries[0].path.clone()
        }
    );
    assert!(engine.cx(Part::Downloads).local(seeded[1].1).await.is_none());
    engine.shutdown().await;
}

#[tokio::test]
async fn data_saver_matches_a_recording_and_falls_back_on_failure() {
    use au_contracts::engine::{PluginState, PluginStatus, SettingsSlice, SourceState, SourceStatus};
    for matched in [true, false] {
        let kit = Kit::new().await;
        let source = add_source(&kit.db, SourceKind::Subsonic, "Server").await;
        let seeded = seed(
            &kit.db,
            source,
            vec![song("source", "Alpha", "Test Artist", "Album", 1)],
        )
        .await;
        let original = Arc::new(Provider::new(source, "https://original.example", flac()));
        let id = SourceId(902);
        let mut plugin = Provider::new(id, "https://plugin.example", flac());
        let mut long = song("long", "Alpha", "Test Artist", "Album", 1);
        long.duration_ms += 20_000;
        plugin.search_hits = vec![
            song("live", "Alpha (Live)", "Test Artist", "Album", 1),
            song("other", "Alpha", "Other Artist", "Album", 1),
            long,
        ];
        if matched {
            let mut exact = song("match", "ALPHA", "Test Artist", "Album", 1);
            exact.duration_ms += 900;
            plugin.search_hits.push(exact);
        }
        let plugin = Arc::new(plugin);
        let engine = kit.engine(vec![original.clone(), plugin.clone()]);
        engine.ready().await;
        let cx = engine.cx(Part::Playback);
        cx.slices.sources.update(|sources| {
            sources.plugins.push(PluginStatus {
                id: "youtube-music".into(),
                name: "YouTube Music".into(),
                description: String::new(),
                version: "1".into(),
                author: String::new(),
                icon: String::new(),
                on: true,
                state: PluginState::Running,
                page: None,
                reaches: None,
                options: Vec::new(),
            });
            let mut config = source_config(SourceKind::HttpPlugin, "YouTube Music");
            config.id = id;
            config.options = serde_json::json!({"plugin":"youtube-music"});
            sources.sources.push(SourceStatus {
                config,
                state: SourceState::Idle,
                tracks: 0,
                last_sync_at: None,
                capabilities: Capabilities::LIVE_SEARCH,
            });
        });
        engine.dispatch(Intent::Settings(SettingsIntent::Set {
            key: SettingKey::Ui(SettingsSlice::DATA_SAVER.into()),
            value: true.into(),
        }));
        let mut settings = engine.slices().settings.clone();
        tokio::time::timeout(Duration::from_secs(5), settings.wait_for(|s| s.data_saver()))
            .await
            .unwrap()
            .unwrap();
        engine.dispatch(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![seeded[0].0]),
            start: Start::First,
            shuffle: None,
        }));
        let played = wait_playing_after(&engine, 0, &kit.audio, seeded[0].1).await;
        assert_eq!(played.track, seeded[0].0);
        assert_eq!(plugin.total_resolves(), usize::from(matched));
        if matched {
            assert_eq!(plugin.calls_for("match"), [Some(64)]);
            assert_eq!(original.total_resolves(), 0);
            let before = loads(&kit.audio);
            kit.audio.emit(AudioEvent::Failed {
                token: played.token,
                error: CoreError::new(ErrorCode::Offline, "link failed"),
            });
            wait_playing_after(&engine, before, &kit.audio, seeded[0].1).await;
        }
        assert_eq!(original.total_resolves(), 1);
        assert_eq!(plugin.total_resolves(), usize::from(matched));
        engine.shutdown().await;
    }
}

#[cfg(feature = "analysis")]
#[tokio::test]
async fn waveform_uses_a_finished_ram_stream_without_another_request() {
    use au_audio::bytes::{ByteOpener, SongCache, Streams};
    use au_contracts::engine::{Query, QueryResult};

    let kit = Kit::new().await;
    let source = add_source(&kit.db, SourceKind::Subsonic, "Server").await;
    let (track, version) = seed(&kit.db, source, vec![song("a", "Alpha", "Test Artist", "Album", 1)]).await[0];
    let bytes = std::fs::read(fixture("sine-1.flac")).unwrap();
    let server = FixtureServer::start(vec![Route::new("/a", bytes)]).await;
    let provider = Arc::new(Provider::new(source, &server.url(), flac()));
    let engine = kit.engine(vec![provider.clone()]);
    engine.ready().await;
    let cx = engine.cx(Part::Discovery);
    let cache = cx.state::<SongCache>();
    cache.configure(true, 1 << 20);
    engine.dispatch(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Tracks(vec![track]),
        start: Start::First,
        shuffle: None,
    }));
    let played = wait_playing_after(&engine, 0, &kit.audio, version).await;
    // Open the fake backend's load exactly once, using the real stream reader.
    let spill = tempfile::tempdir().unwrap();
    let streams = Streams::new(cx.net().unwrap().clone(), spill.path().into(), kit.rt.clone())
        .in_memory(cache.clone(), played.token)
        .whole(Arc::default());
    let mut opened = streams.open(played.source).await.unwrap();
    let mut progress = opened.arrived.take().unwrap();
    tokio::time::timeout(
        Duration::from_secs(10),
        progress.wait_for(|_| cache.source(version).is_some()),
    )
    .await
    .unwrap()
    .unwrap();
    drop(opened);
    let before = (server.requests().len(), provider.total_resolves());
    let answer = tokio::time::timeout(Duration::from_secs(10), engine.query(Query::Waveform { track }))
        .await
        .expect("a RAM stream has no Stored event")
        .unwrap();
    assert!(matches!(answer, QueryResult::Waveform(peaks) if peaks.len() == 400));
    assert_eq!((server.requests().len(), provider.total_resolves()), before);
    assert_eq!(std::fs::read_dir(spill.path()).unwrap().count(), 0);
    engine.shutdown().await;
}

#[tokio::test]
async fn played_streams_are_kept() {
    let kit = Kit::new().await;
    let source = add_source(&kit.db, SourceKind::Subsonic, "Server").await;
    let seeded = seed(
        &kit.db,
        source,
        vec![
            song("a", "Alpha", "Test Artist", "Album One", 1),
            song("b", "Beta", "Test Artist", "Album One", 2),
        ],
    )
    .await;
    let server = FixtureServer::start(vec![Route::new("/a", bytes(1)), Route::new("/b", bytes(2))]).await;
    let provider = Arc::new(Provider::new(source, &server.url(), flac()));
    let media: Arc<dyn MediaProvider> = provider.clone();
    let engine = kit.engine(vec![media]);
    engine.ready().await;

    let before = loads(&kit.audio);
    engine.dispatch(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Tracks(vec![seeded[0].0]),
        start: Start::First,
        shuffle: None,
    }));
    let played = wait_playing_after(&engine, before, &kit.audio, seeded[0].1).await;
    assert!(!engine.slices().playback.borrow().transcoded);
    let stream = vec![5u8; 1_100];
    kit.files
        .write("/data/stream-a", stream.clone())
        .await
        .expect("stream file");
    kit.audio.emit(AudioEvent::Stored {
        token: played.token,
        path: "/data/stream-a".to_owned(),
    });
    let cached = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(StreamSource::File { path }) = engine.cx(Part::Downloads).local(seeded[0].1).await
                && path.starts_with("/cache/playback/")
            {
                return path;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the played stream to be kept");
    assert_eq!(kit.files.read(&cached).await.expect("cached bytes"), stream);
    let entries = MediaRepo::new(kit.db.clone())
        .cache_entries(CACHE_KIND)
        .await
        .expect("cache entries");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].key, seeded[0].1.0.to_string());
    assert_eq!(entries[0].path, cached);
    wait_slice(&engine, "cache bytes in the slice", |slice| {
        slice.cache_bytes >= stream.len() as u64
    })
    .await;

    // A stream the server made smaller for a metered or capped network is not kept as the version's file.
    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::PlaybackQualityWifi,
        value: serde_json::to_value(Quality::Kbps128).expect("quality json"),
    }));
    let mut settings = engine.slices().settings.clone();
    tokio::time::timeout(Duration::from_secs(10), async {
        settings
            .wait_for(|slice| slice.quality_wifi() == Quality::Kbps128)
            .await
            .expect("settings to change");
    })
    .await
    .expect("the quality setting to arrive");

    let before = loads(&kit.audio);
    engine.dispatch(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Tracks(vec![seeded[1].0]),
        start: Start::First,
        shuffle: None,
    }));
    let transcoded = wait_playing_after(&engine, before, &kit.audio, seeded[1].1).await;
    assert!(engine.slices().playback.borrow().transcoded);
    kit.files.write("/data/stream-b", bytes(9)).await.expect("stream file");
    kit.audio.emit(AudioEvent::Stored {
        token: transcoded.token,
        path: "/data/stream-b".to_owned(),
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        engine.cx(Part::Downloads).local(seeded[1].1).await.is_none(),
        "a transcoded stream must not be kept as the song's original file"
    );
    engine.cx(Part::Downloads).emit(Event::StreamStored {
        version: seeded[1].1,
        path: "/data/stream-b".to_owned(),
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        engine.cx(Part::Downloads).local(seeded[1].1).await.is_none(),
        "the handler must refuse a stream while that version is playing transcoded"
    );
    engine.shutdown().await;
}

#[tokio::test]
async fn pause_and_resume_survive_restart() {
    let kit = Kit::new().await;
    let source = add_source(&kit.db, SourceKind::Subsonic, "Server").await;
    let seeded = seed(&kit.db, source, vec![song("a", "Alpha", "Test Artist", "Album One", 1)]).await;
    let server = FixtureServer::start(vec![Route::new("/a", bytes(1)).delay_ms(1_000)]).await;
    let provider = Arc::new(Provider::new(source, &server.url(), flac()));
    let media: Arc<dyn MediaProvider> = provider.clone();
    let engine = kit.engine(vec![media]);
    engine.ready().await;

    engine.dispatch(Intent::Download(DownloadIntent::Add {
        what: PlayTarget::Tracks(vec![seeded[0].0]),
        quality: Quality::Original,
    }));
    engine.dispatch(Intent::Download(DownloadIntent::PauseAll));
    wait_slice(&engine, "the download to pause", |slice| {
        slice.paused
            && slice
                .items
                .iter()
                .any(|item| item.version == seeded[0].1 && item.state == DownloadState::Paused)
    })
    .await;
    engine.shutdown().await;

    let media: Arc<dyn MediaProvider> = provider.clone();
    let engine = kit.engine(vec![media]);
    engine.ready().await;
    wait_slice(&engine, "the pause to come back", |slice| {
        slice.paused
            && slice
                .items
                .iter()
                .any(|item| item.version == seeded[0].1 && item.state == DownloadState::Paused)
    })
    .await;

    engine.dispatch(Intent::Download(DownloadIntent::ResumeAll));
    wait_slice(&engine, "the download to go on", |slice| {
        !slice.paused && slice.items.iter().all(|item| item.state != DownloadState::Paused)
    })
    .await;
    let slice = wait_state(&engine, seeded[0].1, DownloadState::Done).await;
    assert!(!slice.paused);
    engine.shutdown().await;
}

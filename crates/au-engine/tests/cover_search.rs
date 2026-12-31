//! Finding covers through the engine, with recorded service answers and a loopback server.
#![cfg(test)]

use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::engine::{
    AlbumFilter, AlbumSort, CoverData, EngineApi, Intent, PlayStatus, PlayTarget, Query, QueryResult, QueueIntent,
    SettingKey, SettingsIntent, Start, TrackFilter, TrackSort,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::model::{AudioFormat, Codec, ReplayGain};
use au_contracts::platform::{Network, Service};
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, RemoteTrack, ScanSink, SourceKind, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};
use au_engine::spine::{Event, Part};
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_library::matching::key_track;
use au_net::http::{BodyStream, Net, NetConfig, Request, Retry, Transport, TransportRequest};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::media::{FoundCover, MediaRepo};
use au_store::settings::SettingsRepo;
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeRuntime, FixtureServer, Route};
use serde_json::{Value, json};
use url::Url;

const DAY_MS: u64 = 86_400_000;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in bytes {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 12);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut checked = Vec::with_capacity(data.len() + 4);
    checked.extend_from_slice(kind);
    checked.extend_from_slice(data);
    out.extend_from_slice(&crc32(&checked).to_be_bytes());
    out
}

/// A valid uncompressed picture, made here so the repository holds no real pictures.
fn picture(side: u32) -> Vec<u8> {
    let mut scanlines = Vec::with_capacity((1 + side * 3) as usize * side as usize);
    for y in 0..side {
        scanlines.push(0);
        for x in 0..side {
            scanlines.push((x % 256) as u8);
            scanlines.push((y % 256) as u8);
            scanlines.push(128);
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let count = scanlines.len().div_ceil(65_535);
    for (index, part) in scanlines.chunks(65_535).enumerate() {
        zlib.push(if index + 1 == count { 1 } else { 0 });
        let len = u16::try_from(part.len()).expect("a zlib block fits");
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(part);
    }
    zlib.extend_from_slice(&adler32(&scanlines).to_be_bytes());
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&side.to_be_bytes());
    header.extend_from_slice(&side.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    out.extend_from_slice(&png_chunk(b"IHDR", &header));
    out.extend_from_slice(&png_chunk(b"IDAT", &zlib));
    out.extend_from_slice(&png_chunk(b"IEND", &[]));
    out
}

#[derive(Clone, Debug)]
struct Seen {
    host: String,
    path: String,
    at_ms: u64,
}

#[derive(Default)]
struct ServerState {
    seen: Vec<Seen>,
    fail: Option<ErrorCode>,
    phase: u32,
    dead: bool,
}

#[derive(Clone)]
struct FakeTransport {
    state: Arc<Mutex<ServerState>>,
    base: String,
    inner: Arc<Net>,
    rt: Arc<FakeRuntime>,
}

impl FakeTransport {
    fn decide(&self, request: &TransportRequest) -> Result<&'static str, CoreError> {
        let host = request.url.host_str().unwrap_or_default().to_owned();
        let path = request.url.path().to_owned();
        if host == "assets.arkpedia.net" {
            // The character of the default lobby. It has nothing to do with covers.
            return Err(CoreError::new(ErrorCode::Offline, "no pictures here"));
        }
        let mut state = lock(&self.state);
        state.seen.push(Seen {
            host: host.clone(),
            path: path.clone(),
            at_ms: self.rt.mono_ms(),
        });
        if let Some(code) = state.fail.clone() {
            return Err(CoreError::new(code, "the test network refuses"));
        }
        Ok(match (host.as_str(), path.as_str()) {
            ("musicbrainz.org", "/ws/2/release-group/") => "/mb",
            ("coverartarchive.org", "/release-group/mbid-1/front-1200") => "/caa",
            ("itunes.apple.com", "/search") => {
                if state.phase == 0 {
                    "/itunes"
                } else {
                    "/itunes2"
                }
            }
            ("api.deezer.com", "/search/album") => "/deezer",
            ("api.deezer.com", "/search") => "/deezer_song",
            ("img.example", "/a/1200x1200bb.jpg") => {
                if state.dead {
                    "/dead"
                } else {
                    "/pic"
                }
            }
            ("img.example", "/good/1200x1200bb.jpg") => "/pic",
            ("img.example", "/shared/1200x1200bb.jpg") => "/pic",
            ("img.example", "/dead.jpg") => "/dead",
            _ => "/missing",
        })
    }
}

impl Transport for FakeTransport {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        let decision = self.decide(&request);
        let base = self.base.clone();
        let inner = self.inner.clone();
        Box::pin(async move {
            let path = decision?;
            let url = Url::parse(&format!("{base}{path}"))
                .map_err(|_| CoreError::new(ErrorCode::Internal, "invalid fixture address"))?;
            let mut fixture = Request::get(url, Service::Assets);
            fixture.retry = Retry::NONE;
            fixture.timeout_ms = 5_000;
            inner.open(fixture).await
        })
    }
}

struct Kit {
    rt: Arc<FakeRuntime>,
    db: Db,
    platform: Arc<FakePlatform>,
    files: Arc<FakeFiles>,
    audio: Arc<FakeAudio>,
    state: Arc<Mutex<ServerState>>,
    net: Arc<Net>,
    _fixture: FixtureServer,
}

fn json_route(path: &str, value: Value) -> Route {
    Route::new(path, value.to_string().into_bytes()).kind("application/json")
}

fn base_routes() -> Vec<Route> {
    vec![
        Route::new("/pic", picture(500)).kind("image/png"),
        Route::new("/dead", Vec::new()).status(404),
        Route::new("/missing", Vec::new()).status(404),
    ]
}

fn empty_album_routes() -> Vec<Route> {
    vec![
        json_route("/mb", json!({"release-groups": []})),
        json_route("/itunes", json!({"results": []})),
        json_route("/deezer", json!({"data": []})),
    ]
}

fn album_itunes_results() -> Value {
    json!({
        "results": [{
            "artistName": "Artist",
            "collectionName": "Album",
            "artworkUrl100": "https://img.example/shared/100x100bb.jpg",
            "releaseDate": "2016-01-01T00:00:00Z"
        }]
    })
}

impl Kit {
    async fn new(extra: Vec<Route>) -> Self {
        let mut routes = base_routes();
        routes.extend(extra);
        let fixture = FixtureServer::start(routes).await;
        let base = fixture.url();
        let rt = FakeRuntime::new();
        let db = rt
            .block_on(Db::open(
                DbConfig {
                    location: DbLocation::Memory,
                    readers: 1,
                },
                rt.clone(),
            ))
            .expect("the test database");
        let platform = FakePlatform::new();
        let files = FakeFiles::new();
        let audio = FakeAudio::new(rt.clone());
        let state = Arc::new(Mutex::new(ServerState::default()));
        let inner = Net::new(NetConfig::new(), rt.clone());
        let transport: Arc<dyn Transport> = Arc::new(FakeTransport {
            state: state.clone(),
            base,
            inner,
            rt: rt.clone(),
        });
        let net = Net::new(
            NetConfig {
                transport: Some(transport),
                ..Default::default()
            },
            rt.clone(),
        );
        Self {
            rt,
            db,
            platform,
            files,
            audio,
            state,
            net,
            _fixture: fixture,
        }
    }

    fn build(&self, settings: &[(SettingKey, Value)]) -> Engine {
        for (key, value) in settings {
            self.rt
                .block_on(SettingsRepo::new(self.db.clone()).set(key.clone(), value.clone()))
                .expect("the setting is saved");
        }
        let engine = EngineBuilder {
            rt: self.rt.clone(),
            platform: self.platform.clone(),
            files: self.files.clone(),
            db: Some(self.db.clone()),
            net: Some(self.net.clone()),
            audio: self.audio.clone(),
            factories: ProviderFactories::new(),
            hooks: Hooks::default(),
        }
        .build();
        self.rt.run_until_idle();
        engine
    }

    fn add_source(&self) -> SourceId {
        self.rt
            .block_on(self.db.write("test source", |tx| {
                tx.execute(
                    "INSERT INTO sources(kind, name, created_at) VALUES ('local', 'Files', 0)",
                    [],
                )?;
                Ok(SourceId(tx.last_insert_rowid()))
            }))
            .expect("a source")
    }

    fn seed(
        &self,
        source: SourceId,
        item: &str,
        title: &str,
        artist: &str,
        album: Option<&str>,
        mbid: Option<&str>,
    ) -> (TrackId, String) {
        self.seed_with_cover(source, item, title, artist, album, mbid, None)
    }

    #[expect(clippy::too_many_arguments, reason = "test fixture helper")]
    fn seed_with_cover(
        &self,
        source: SourceId,
        item: &str,
        title: &str,
        artist: &str,
        album: Option<&str>,
        mbid: Option<&str>,
        cover_key: Option<&str>,
    ) -> (TrackId, String) {
        let remote = RemoteTrack {
            item: item.into(),
            title: title.into(),
            artists: vec![artist.into()],
            album: album.map(str::to_owned),
            album_artist: album.map(|_| artist.to_owned()),
            disc_no: Some(1),
            track_no: Some(1),
            year: Some(2016),
            genres: Vec::new(),
            duration_ms: 200_000,
            format: AudioFormat {
                codec: Codec::Flac,
                sample_rate_hz: Some(44_100),
                bit_depth: Some(16),
                channels: Some(2),
                bitrate_kbps: None,
            },
            size_bytes: Some(1_000),
            path: None,
            cover_key: cover_key.map(str::to_owned),
            mbid_recording: None,
            mbid_album: mbid.map(str::to_owned),
            gain: ReplayGain::default(),
            liked: None,
            rating: None,
            play_count: None,
            last_played_at: None,
            added_at: Some(1),
            modified_at: Some(1),
            compilation: Some(false),
        };
        let keyed = key_track(source, &remote, None);
        let key = match &keyed.album {
            Some(album) => album.key.clone(),
            None => format!("song:{}", keyed.key),
        };
        self.rt
            .block_on(LibraryRepo::new(self.db.clone()).upsert(source, vec![keyed]))
            .expect("the song is stored");
        let page = self
            .rt
            .block_on(LibraryRepo::new(self.db.clone()).tracks(TrackFilter::All, TrackSort::default(), 0, 500))
            .expect("the tracks");
        let track = page
            .items
            .into_iter()
            .find(|track| {
                track
                    .versions
                    .iter()
                    .any(|version| version.source == source && version.item == item)
            })
            .expect("the seeded song is in the library");
        (track.id, key)
    }

    fn found(&self, key: &str) -> Option<FoundCover> {
        self.rt
            .block_on(MediaRepo::new(self.db.clone()).found_cover(key))
            .expect("found cover read")
    }
}

fn seen(kit: &Kit) -> Vec<Seen> {
    lock(&kit.state).seen.clone()
}

fn set_state(kit: &Kit, change: impl FnOnce(&mut ServerState)) {
    change(&mut lock(&kit.state));
}

async fn settle(kit: &Kit) {
    for _ in 0..32 {
        kit.rt.run_until_idle();
        tokio::task::yield_now().await;
    }
    kit.rt.run_until_idle();
}

async fn until(kit: &Kit, max_ms: u64, mut done: impl FnMut(&Kit) -> bool) {
    let start = kit.rt.mono_ms();
    loop {
        settle(kit).await;
        if done(kit) {
            return;
        }
        if kit.rt.mono_ms().saturating_sub(start) >= max_ms {
            return;
        }
        kit.rt.advance_ms(100);
    }
}

async fn drive<T>(kit: &Kit, future: impl Future<Output = T>) -> T {
    tokio::pin!(future);
    for _ in 0..5_000 {
        kit.rt.advance_ms(10);
        settle(kit).await;
        tokio::select! {
            biased;
            value = &mut future => return value,
            _ = tokio::task::yield_now() => {}
        }
    }
    panic!("the driven future did not finish");
}

struct TestProvider {
    source: SourceId,
}

fn not_used<'a, T: 'a>() -> BoxFut<'a, Result<T, CoreError>> {
    Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "not used")) })
}

impl MediaProvider for TestProvider {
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
        not_used()
    }

    fn scan<'a>(&'a self, _: Option<SyncCursor>, _: &'a mut dyn ScanSink) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        not_used()
    }

    fn resolve<'a>(&'a self, item: &'a str, _: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(async move { Ok(StreamSource::File { path: item.into() }) })
    }
}

fn query_answer(engine: &Engine, kit: &Kit, query: Query) -> Result<QueryResult, CoreError> {
    kit.rt.block_on(engine.query(query))
}

#[tokio::test]
async fn link_is_saved_and_shown() {
    let kit = Kit::new(vec![Route::new("/caa", picture(500)).kind("image/png")]).await;
    let started = kit.rt.mono_ms();
    // The lyrics of the playing song are looked for at once; here only the cover counts.
    let engine = kit.build(&[(SettingKey::LyricsOnline, Value::Bool(false))]);
    let source = kit.add_source();
    let (first, key) = kit.seed(
        source,
        "one.flac",
        "First Song",
        "Artist",
        Some("Album"),
        Some("mbid-1"),
    );
    let (_second, _) = kit.seed(
        source,
        "two.flac",
        "Second Song",
        "Artist",
        Some("Album"),
        Some("mbid-1"),
    );
    assert_eq!(key, "album|artist");

    engine
        .cx(Part::Playback)
        .providers
        .put(Arc::new(TestProvider { source }));
    engine.dispatch(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Tracks(vec![first]),
        start: Start::First,
        shuffle: None,
    }));
    // Let both runtimes process the play request without advancing the cover-search clock.
    settle(&kit).await;
    let playing = engine.slices().playback.borrow().clone();
    assert_eq!(playing.status, PlayStatus::Playing);
    assert_eq!(playing.track.as_ref().map(|track| track.id), Some(first));
    // Playback retries the current cover immediately, before the background library sweep.
    until(&kit, 10_000, |kit| {
        kit.found(&key).is_some_and(|found| found.cover.is_some())
    })
    .await;
    let requests = seen(&kit);
    assert!(
        requests
            .iter()
            .any(|r| r.host == "coverartarchive.org" && r.at_ms - started < 5_000),
        "{requests:?}"
    );
    let found = kit
        .found(&key)
        .unwrap_or_else(|| panic!("missing saved cover after {requests:?}"));
    let cover = found.cover.expect("a cover id");
    assert_eq!(
        found.url.as_deref(),
        Some("https://coverartarchive.org/release-group/mbid-1/front-1200")
    );

    let albums = kit
        .rt
        .block_on(LibraryRepo::new(kit.db.clone()).albums(AlbumFilter::All, AlbumSort::default(), 0, 10))
        .expect("the albums");
    let album = albums.items.first().expect("the album").id;
    let artists = kit
        .rt
        .block_on(LibraryRepo::new(kit.db.clone()).artists(0, 10))
        .expect("the artists");
    let artist = artists.items.first().expect("the artist").id;

    let QueryResult::Album(detail) = query_answer(&engine, &kit, Query::Album { id: album }).expect("the album page")
    else {
        panic!("not an album");
    };
    assert_eq!(detail.album.cover, Some(cover));
    for track in detail.discs.iter().flatten() {
        assert_eq!(track.cover, Some(cover));
    }
    let QueryResult::Tracks(page) = query_answer(
        &engine,
        &kit,
        Query::Tracks {
            filter: TrackFilter::Album(album),
            sort: TrackSort::default(),
            offset: 0,
            limit: 10,
        },
    )
    .expect("the tracks") else {
        panic!("not tracks");
    };
    assert_eq!(page.items.len(), 2);
    assert!(page.items.iter().all(|track| track.cover == Some(cover)));
    let QueryResult::Artist(detail) = query_answer(&engine, &kit, Query::Artist { id: artist }).expect("the artist")
    else {
        panic!("not an artist");
    };
    assert_eq!(detail.artist.cover, Some(cover));

    let before_cover = seen(&kit).len();
    let first_cover = drive(&kit, engine.query(Query::Cover { id: cover, px: 128 })).await;
    let QueryResult::Cover(data) = first_cover.expect("the cover is served") else {
        panic!("not a cover");
    };
    match data {
        CoverData::Path(path) => assert!(!path.is_empty()),
        CoverData::Bytes(bytes) => assert!(!bytes.is_empty()),
        _ => panic!("a path or bytes"),
    }
    assert_eq!(
        seen(&kit).len(),
        before_cover + 1,
        "the first load comes from the network"
    );
    let _ = drive(&kit, engine.query(Query::Cover { id: cover, px: 128 }))
        .await
        .expect("the cover stays cached");
    assert_eq!(seen(&kit).len(), before_cover + 1, "it is in the cache like any other");

    settle(&kit).await;
    let playing = engine.slices().playback.borrow().clone();
    assert_eq!(playing.track.as_ref().and_then(|track| track.cover), Some(cover));
    assert_eq!(
        engine
            .slices()
            .queue
            .borrow()
            .current
            .as_ref()
            .and_then(|item| item.cover),
        Some(cover)
    );
}

#[tokio::test]
async fn asked_once() {
    let kit = Kit::new(empty_album_routes()).await;
    let engine = kit.build(&[]);
    let source = kit.add_source();
    let (_track, key) = kit.seed(source, "one.flac", "Song", "Artist", Some("Album"), None);
    until(&kit, 10_000, |kit| kit.found(&key).is_some()).await;
    let miss = kit.found(&key).expect("a miss is remembered");
    assert_eq!(miss.cover, None);
    let searched_at = miss.searched_at;
    let after_first = seen(&kit).len();
    assert!(after_first > 0, "the services were asked");

    engine.cx(Part::Covers).emit(Event::ScanFinished { source });
    kit.rt.advance_ms(29 * DAY_MS);
    settle(&kit).await;
    assert_eq!(
        seen(&kit).len(),
        after_first,
        "a miss is not asked again within 30 days"
    );

    kit.rt.advance_ms(DAY_MS);
    settle(&kit).await;
    engine.cx(Part::Covers).emit(Event::ScanFinished { source });
    until(&kit, 15_000, |kit| {
        kit.found(&key).is_some_and(|found| found.searched_at > searched_at)
    })
    .await;
    assert!(seen(&kit).len() > after_first, "after 30 days it is asked again");

    // Offline, a timeout and a 5xx are not "not found".
    for code in [ErrorCode::Offline, ErrorCode::Timeout, ErrorCode::Internal] {
        let kit = Kit::new(vec![
            json_route("/mb", json!({"release-groups": []})),
            json_route("/itunes", album_itunes_results()),
            json_route("/deezer", json!({"data": []})),
        ])
        .await;
        let engine = kit.build(&[]);
        let source = kit.add_source();
        let (_, key) = kit.seed(source, "one.flac", "Song", "Artist", Some("Album"), None);
        set_state(&kit, |state| state.fail = Some(code.clone()));
        until(&kit, 10_000, |kit| !seen(kit).is_empty()).await;
        settle(&kit).await;
        assert_eq!(kit.found(&key), None, "{code:?} is not saved as a miss");
        set_state(&kit, |state| state.fail = None);
        engine.cx(Part::Covers).emit(Event::ScanFinished { source });
        until(&kit, 15_000, |kit| {
            kit.found(&key).is_some_and(|found| found.cover.is_some())
        })
        .await;
        assert!(
            kit.found(&key).and_then(|found| found.cover).is_some(),
            "{code:?} can be asked again"
        );
    }
}

#[tokio::test]
async fn off_means_no_request() {
    let routes = || {
        vec![
            json_route("/mb", json!({"release-groups": []})),
            json_route("/itunes", album_itunes_results()),
            json_route("/deezer", json!({"data": []})),
        ]
    };
    let kit = Kit::new(routes()).await;
    let engine = kit.build(&[(SettingKey::CoversOnline, Value::Bool(false))]);
    let source = kit.add_source();
    let (_, key) = kit.seed(source, "one.flac", "Song", "Artist", Some("Album"), None);
    kit.rt.advance_ms(10_000);
    settle(&kit).await;
    assert!(seen(&kit).is_empty(), "covers.online off means no request");
    assert_eq!(kit.found(&key), None);

    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::CoversOnline,
        value: Value::Bool(true),
    }));
    settle(&kit).await;
    until(&kit, 15_000, |kit| {
        kit.found(&key).is_some_and(|found| found.cover.is_some())
    })
    .await;
    assert!(!seen(&kit).is_empty(), "switching it on asks again");

    let kit = Kit::new(routes()).await;
    let _engine = kit.build(&[
        (SettingKey::CoversOnline, Value::Bool(true)),
        (SettingKey::PrivacyOfflineOnly, Value::Bool(true)),
    ]);
    let source = kit.add_source();
    kit.seed(source, "one.flac", "Song", "Artist", Some("Album"), None);
    kit.rt.advance_ms(10_000);
    settle(&kit).await;
    assert!(seen(&kit).is_empty(), "offline only wins");

    let kit = Kit::new(routes()).await;
    let _engine = kit.build(&[]);
    kit.platform.set_network(Network::Offline);
    let source = kit.add_source();
    kit.seed(source, "one.flac", "Song", "Artist", Some("Album"), None);
    kit.rt.advance_ms(10_000);
    settle(&kit).await;
    assert!(seen(&kit).is_empty(), "an offline device asks nothing");
}

#[tokio::test]
async fn polite() {
    let kit = Kit::new(vec![
        json_route(
            "/mb",
            json!({
                "release-groups": [
                    {
                        "id": "mbid-1",
                        "title": "Album A",
                        "first-release-date": "2016",
                        "artist-credit": [{"name": "Artist A"}]
                    },
                    {
                        "id": "mbid-1",
                        "title": "Album B",
                        "first-release-date": "2016",
                        "artist-credit": [{"name": "Artist B"}]
                    },
                    {
                        "id": "mbid-1",
                        "title": "Album C",
                        "first-release-date": "2016",
                        "artist-credit": [{"name": "Artist C"}]
                    }
                ]
            }),
        ),
        Route::new("/caa", picture(500)).kind("image/png"),
    ])
    .await;
    let engine = kit.build(&[]);
    let source = kit.add_source();
    let (_, key_a) = kit.seed(source, "a.flac", "Song A", "Artist A", Some("Album A"), None);
    let (_, key_b) = kit.seed(source, "b.flac", "Song B", "Artist B", Some("Album B"), None);

    kit.rt.advance_ms(4_999);
    settle(&kit).await;
    assert!(seen(&kit).is_empty(), "five seconds after the app starts");
    engine
        .cx(Part::Covers)
        .slices
        .playback
        .update(|slice| slice.status = PlayStatus::Loading);
    kit.rt.advance_ms(10_000);
    settle(&kit).await;
    assert!(seen(&kit).is_empty(), "never while a song is loading");

    engine
        .cx(Part::Covers)
        .slices
        .playback
        .update(|slice| slice.status = PlayStatus::Playing);
    until(&kit, 20_000, |kit| {
        kit.found(&key_a).is_some_and(|found| found.cover.is_some())
            && kit.found(&key_b).is_some_and(|found| found.cover.is_some())
    })
    .await;
    let asked = seen(&kit);
    let hosts: Vec<&str> = asked.iter().map(|seen| seen.host.as_str()).collect();
    assert_eq!(
        hosts,
        [
            "musicbrainz.org",
            "coverartarchive.org",
            "musicbrainz.org",
            "coverartarchive.org"
        ],
        "one album at a time"
    );
    let musicbrainz: Vec<u64> = asked
        .iter()
        .filter(|seen| seen.host == "musicbrainz.org")
        .map(|seen| seen.at_ms)
        .collect();
    assert!(
        musicbrainz[1].saturating_sub(musicbrainz[0]) >= 1_000,
        "{musicbrainz:?}"
    );
    let archive: Vec<u64> = asked
        .iter()
        .filter(|seen| seen.host == "coverartarchive.org")
        .map(|seen| seen.at_ms)
        .collect();
    assert!(archive[1].saturating_sub(archive[0]) >= 1_000, "{archive:?}");

    let (_, key_c) = kit.seed(source, "c.flac", "Song C", "Artist C", Some("Album C"), None);
    let before = seen(&kit).len();
    engine.cx(Part::Covers).emit(Event::ScanFinished { source });
    kit.rt.advance_ms(4_999);
    settle(&kit).await;
    assert_eq!(seen(&kit).len(), before, "five seconds after a scan");
    until(&kit, 10_000, |kit| {
        kit.found(&key_c).is_some_and(|found| found.cover.is_some())
    })
    .await;
    assert!(seen(&kit).len() > before, "a finished scan starts another search");
}

#[tokio::test]
async fn dead_link_searches_again() {
    let kit = Kit::new(vec![
        json_route("/mb", json!({"release-groups": []})),
        json_route(
            "/itunes",
            json!({"results": [{
                "artistName": "Artist",
                "collectionName": "Album",
                "artworkUrl100": "https://img.example/a/100x100bb.jpg",
                "releaseDate": "2016-01-01T00:00:00Z"
            }]}),
        ),
        json_route(
            "/itunes2",
            json!({"results": [{
                "artistName": "Artist",
                "collectionName": "Album",
                "artworkUrl100": "https://img.example/good/100x100bb.jpg",
                "releaseDate": "2016-01-01T00:00:00Z"
            }]}),
        ),
        json_route("/deezer", json!({"data": []})),
    ])
    .await;
    let engine = kit.build(&[]);
    let source = kit.add_source();
    let (_, key) = kit.seed(source, "one.flac", "Song", "Artist", Some("Album"), None);
    until(&kit, 10_000, |kit| {
        kit.found(&key).is_some_and(|found| found.cover.is_some())
    })
    .await;
    let dead = kit.found(&key).expect("found once");
    let dead_cover = dead.cover.expect("a cover");
    assert_eq!(dead.url.as_deref(), Some("https://img.example/a/1200x1200bb.jpg"));

    set_state(&kit, |state| {
        state.phase = 1;
        state.dead = true;
    });
    let answer = drive(
        &kit,
        engine.query(Query::Cover {
            id: dead_cover,
            px: 128,
        }),
    )
    .await;
    assert_eq!(answer.unwrap_err().code, ErrorCode::NotFound);
    assert!(kit.found(&key).is_none(), "the dead link is forgotten");

    until(&kit, 20_000, |kit| {
        kit.found(&key)
            .is_some_and(|found| found.url.as_deref() == Some("https://img.example/good/1200x1200bb.jpg"))
    })
    .await;
    let found = kit.found(&key).expect("found again");
    let cover = found.cover.expect("a new cover");
    assert_ne!(cover, dead_cover);
    let album = kit
        .rt
        .block_on(LibraryRepo::new(kit.db.clone()).albums(AlbumFilter::All, AlbumSort::default(), 0, 10))
        .expect("the albums");
    let QueryResult::Album(detail) =
        query_answer(&engine, &kit, Query::Album { id: album.items[0].id }).expect("the album page")
    else {
        panic!("not an album");
    };
    assert_eq!(detail.album.cover, Some(cover));
}

#[tokio::test]
async fn video_site_song_finds_its_cover() {
    let kit = Kit::new(vec![json_route(
        "/itunes",
        json!({"results": [{
            "trackName": "Song Name",
            "artistName": "Real Singer",
            "trackTimeMillis": 201_000,
            "artworkUrl100": "https://img.example/shared/100x100bb.jpg"
        }]}),
    )])
    .await;
    let _engine = kit.build(&[]);
    let source = kit.add_source();
    let (track, key) = kit.seed(
        source,
        "video.flac",
        "Song Name [Official Video]",
        "Some Label - Topic",
        None,
        None,
    );
    assert!(key.starts_with("song:"), "{key}");
    until(&kit, 10_000, |kit| {
        kit.found(&key).is_some_and(|found| found.cover.is_some())
    })
    .await;
    let found = kit.found(&key).expect("the song cover");
    let cover = found.cover.expect("a cover id");
    assert_eq!(found.url.as_deref(), Some("https://img.example/shared/1200x1200bb.jpg"));
    assert_eq!(
        kit.rt
            .block_on(LibraryRepo::new(kit.db.clone()).track(track))
            .expect("the song")
            .cover,
        Some(cover)
    );
    let asked = seen(&kit);
    assert_eq!(asked.len(), 2, "the song search and its picture: {asked:?}");
    assert_eq!(asked[0].host, "itunes.apple.com");
    assert_eq!(asked[0].path, "/search");
    assert_eq!(asked[1].host, "img.example");
}

#[tokio::test]
async fn discord_prefers_public_msr_art_even_after_a_search_miss() {
    let kit = Kit::new(vec![]).await;
    let engine = kit.build(&[
        (SettingKey::CoversOnline, Value::Bool(false)),
        (SettingKey::DiscordPresence, Value::Bool(true)),
    ]);
    let source = kit.add_source();
    let art = "https://web.hycdn.cn/siren/pic/20250101/0123456789abcdef0123456789abcdef.jpg";
    let (track, key) = kit.seed_with_cover(source, "id1", "Song", "Artist", Some("Album"), None, Some(art));
    let cx = engine.cx(Part::Covers);
    let lookup = |id| au_engine::handlers::covers::playing_cover_url(&cx, id);
    assert_eq!(drive(&kit, lookup(track)).await, None, "a local file key is private");
    kit.rt
        .block_on(kit.db.write("plugin fixture", move |tx| {
            tx.execute(
                r#"UPDATE sources SET kind = 'httpPlugin', options_json = '{"plugin":"monster-siren"}' WHERE id = ?1"#,
                [source.0],
            )?;
            Ok(())
        }))
        .unwrap();
    kit.rt
        .block_on(MediaRepo::new(kit.db.clone()).mark_cover_not_found(&key, kit.rt.unix_ms()))
        .unwrap();
    assert_eq!(drive(&kit, lookup(track)).await.as_deref(), Some(art));
    let (signed, _) = kit.seed_with_cover(
        source,
        "id2",
        "Second",
        "Artist",
        None,
        None,
        Some(&format!("{art}?sig=test")),
    );
    assert_eq!(drive(&kit, lookup(signed)).await, None);
    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::PrivacyOfflineOnly,
        value: Value::Bool(true),
    }));
    settle(&kit).await;
    assert_eq!(drive(&kit, lookup(track)).await, None);
    assert!(seen(&kit).is_empty());
}

#[tokio::test]
async fn discord_navidrome_uses_public_art_without_exposing_the_server_cover() {
    let kit = Kit::new(vec![]).await;
    let engine = kit.build(&[
        (SettingKey::CoversOnline, Value::Bool(false)),
        (SettingKey::DiscordPresence, Value::Bool(true)),
    ]);
    let source = kit.add_source();
    kit.rt
        .block_on(kit.db.write("Navidrome fixture", move |tx| {
            tx.execute("UPDATE sources SET kind = 'subsonic' WHERE id = ?1", [source.0])?;
            Ok(())
        }))
        .unwrap();
    let (track, key) = kit.seed_with_cover(
        source,
        "nd-track",
        "Song",
        "Artist",
        Some("Album"),
        None,
        Some("nd-cover-id"),
    );
    let cx = engine.cx(Part::Covers);
    let lookup = || au_engine::handlers::covers::playing_cover_url(&cx, track);
    assert_eq!(drive(&kit, lookup()).await, None);
    let public = "https://art.example.org/album.png";
    kit.rt
        .block_on(MediaRepo::new(kit.db.clone()).save_found_cover(&key, public, kit.rt.unix_ms()))
        .unwrap();
    assert_eq!(drive(&kit, lookup()).await.as_deref(), Some(public));
    assert!(seen(&kit).is_empty());
}

#[tokio::test]
async fn discord_cover_uses_cache_and_keeps_local_cover() {
    let kit = Kit::new(vec![Route::new("/caa", picture(500)).kind("image/png")]).await;
    let engine = kit.build(&[
        (SettingKey::LyricsOnline, Value::Bool(false)),
        (SettingKey::DiscordPresence, Value::Bool(true)),
    ]);
    let source = kit.add_source();
    let (track, key) = kit.seed_with_cover(
        source,
        "local.flac",
        "Song With Cover",
        "Artist",
        Some("Album"),
        Some("mbid-1"),
        Some("local-cover.jpg"),
    );
    let local_cover = kit
        .rt
        .block_on(LibraryRepo::new(kit.db.clone()).track(track))
        .expect("the track")
        .cover
        .expect("local cover id");

    let url = drive(
        &kit,
        au_engine::handlers::covers::playing_cover_url(&engine.cx(Part::Covers), track),
    )
    .await;
    assert_eq!(
        url.as_deref(),
        Some("https://coverartarchive.org/release-group/mbid-1/front-1200")
    );
    assert_eq!(
        kit.rt
            .block_on(LibraryRepo::new(kit.db.clone()).track(track))
            .expect("the track")
            .cover,
        Some(local_cover),
        "local cover is never replaced by the online cover"
    );
    let after_first = seen(&kit).len();
    assert!(after_first > 0);
    assert_eq!(
        kit.found(&key).and_then(|found| found.url),
        Some("https://coverartarchive.org/release-group/mbid-1/front-1200".into())
    );

    let cached = drive(
        &kit,
        au_engine::handlers::covers::playing_cover_url(&engine.cx(Part::Covers), track),
    )
    .await;
    assert_eq!(cached, url);
    assert_eq!(seen(&kit).len(), after_first, "cache hit incurs no extra HTTP request");
}

#[tokio::test]
async fn discord_cover_caches_miss_and_respects_privacy() {
    let kit = Kit::new(empty_album_routes()).await;
    let engine = kit.build(&[
        (SettingKey::LyricsOnline, Value::Bool(false)),
        (SettingKey::DiscordPresence, Value::Bool(false)),
    ]);
    let source = kit.add_source();
    let (track, key) = kit.seed_with_cover(
        source,
        "local.flac",
        "Unknown Song",
        "Unknown Artist",
        Some("Unknown Album"),
        None,
        Some("local-cover.jpg"),
    );

    assert_eq!(
        drive(
            &kit,
            au_engine::handlers::covers::playing_cover_url(&engine.cx(Part::Covers), track),
        )
        .await,
        None
    );
    assert!(seen(&kit).is_empty(), "discord.presence off means no request");
    assert!(kit.found(&key).is_none());

    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::DiscordPresence,
        value: Value::Bool(true),
    }));
    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::PrivacyOfflineOnly,
        value: Value::Bool(true),
    }));
    settle(&kit).await;
    assert_eq!(
        drive(
            &kit,
            au_engine::handlers::covers::playing_cover_url(&engine.cx(Part::Covers), track),
        )
        .await,
        None
    );
    assert!(seen(&kit).is_empty(), "offline-only blocks lookups");
    assert!(kit.found(&key).is_none());

    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::PrivacyOfflineOnly,
        value: Value::Bool(false),
    }));
    settle(&kit).await;
    assert_eq!(
        drive(
            &kit,
            au_engine::handlers::covers::playing_cover_url(&engine.cx(Part::Covers), track),
        )
        .await,
        None
    );
    let after_miss = seen(&kit).len();
    assert!(after_miss > 0, "first lookup searches online");
    assert_eq!(kit.found(&key).and_then(|found| found.cover), None);
    assert!(kit.found(&key).is_some(), "miss is remembered");

    assert_eq!(
        drive(
            &kit,
            au_engine::handlers::covers::playing_cover_url(&engine.cx(Part::Covers), track),
        )
        .await,
        None
    );
    assert_eq!(seen(&kit).len(), after_miss, "cached miss skips extra HTTP requests");

    kit.rt.advance_ms(30 * DAY_MS);
    settle(&kit).await;
    assert_eq!(
        drive(
            &kit,
            au_engine::handlers::covers::playing_cover_url(&engine.cx(Part::Covers), track),
        )
        .await,
        None
    );
    assert!(seen(&kit).len() > after_miss, "after 30 days the miss is retried");
}

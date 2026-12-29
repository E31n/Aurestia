//! Scrobbling: when a play counts, what is sent now, and what waits for a later connection.
#![cfg(test)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::engine::{
    EngineApi, Intent, LoginService, LoginState, SettingKey, SettingsIntent, TrackFilter, TrackSort, UiRequest,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs, VersionId};
use au_contracts::model::{AudioFormat, Codec, ReplayGain};
use au_contracts::platform::{Platform, Secret, SecretStore};
use au_contracts::provider::{Capabilities, MediaProvider, RemoteTrack, SourceConfig, SourceKind};
use au_contracts::rt::{BoxFut, Runtime};
use au_engine::handlers::scrobble::LastFmKeys;
use au_engine::spine::{Event, Part};
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_net::http::{BodyStream, Net, NetConfig, Request, Retry, Transport, TransportRequest};
use au_scrobble::{LASTFM_LANE, LISTENBRAINZ_LANE, LastFmApp};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::outbox::OutboxRepo;
use au_store::settings::SettingsRepo;
use au_store::sources::SourceRepo;
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeProvider, FakeRuntime, FixtureServer, Route, START};
use serde_json::Value;
use url::Url;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Debug)]
struct Seen {
    url: Url,
    body: String,
    offline: bool,
}

impl Seen {
    fn path(&self) -> &str {
        self.url.path()
    }

    fn params(&self) -> BTreeMap<String, String> {
        params_of(&self.url, &self.body)
    }
}

fn params_of(url: &Url, body: &str) -> BTreeMap<String, String> {
    let query = url.query().unwrap_or("");
    let bytes = if body.is_empty() {
        query.as_bytes()
    } else {
        body.as_bytes()
    };
    let mut params = BTreeMap::new();
    for (name, value) in url::form_urlencoded::parse(bytes) {
        params.insert(name.into_owned(), value.into_owned());
    }
    params
}

#[derive(Default)]
struct ServerState {
    seen: Vec<Seen>,
    offline: bool,
    lb_revoked: bool,
    lastfm_approved: bool,
    lastfm_revoked: bool,
}

#[derive(Clone)]
struct FakeTransport {
    state: Arc<Mutex<ServerState>>,
    base: String,
    inner: Arc<Net>,
}

impl FakeTransport {
    fn decide(&self, request: &TransportRequest) -> Result<&'static str, CoreError> {
        let url = &request.url;
        let body = String::from_utf8_lossy(request.body.as_bytes()).into_owned();
        let auth = request.headers.get("authorization").map(str::to_owned);
        let mut state = lock(&self.state);
        let offline = state.offline;
        state.seen.push(Seen {
            url: url.clone(),
            body: body.clone(),
            offline,
        });
        if offline {
            return Err(CoreError::new(ErrorCode::Offline, "the test network is offline"));
        }
        let host = url.host_str().unwrap_or_default();
        if host == "api.listenbrainz.org" {
            return Ok(match url.path() {
                "/1/validate-token" if auth.as_deref() == Some("Token other-token") => "/lb_other",
                "/1/validate-token" if auth.as_deref() == Some("Token good-token") => "/lb_valid",
                "/1/validate-token" => "/lb_invalid",
                "/1/submit-listens" if !state.lb_revoked && auth.as_deref() == Some("Token good-token") => "/lb_ok",
                "/1/submit-listens" => "/lb_unauthorized",
                _ => "/missing",
            });
        }
        if host == "ws.audioscrobbler.com" && url.path() == "/2.0/" {
            let params = params_of(url, &body);
            let method = params.get("method").map(String::as_str).unwrap_or_default();
            return Ok(match method {
                "auth.getToken" => "/fm_token",
                "auth.getSession" if state.lastfm_approved => "/fm_session",
                "auth.getSession" => "/fm_pending",
                "track.scrobble" if state.lastfm_revoked => "/fm_revoked",
                "track.scrobble" => "/fm_scrobble_ok",
                "track.updateNowPlaying" => "/fm_now_playing",
                _ => "/fm_bad",
            });
        }
        Ok("/missing")
    }
}

impl Transport for FakeTransport {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        let path = self.decide(&request);
        Box::pin(async move {
            let path = path?;
            let url = Url::parse(&format!("{}{path}", self.base))
                .map_err(|_| CoreError::new(ErrorCode::Internal, "invalid fixture address"))?;
            let mut inner = Request::get(url, request.service.clone());
            inner.retry = Retry::NONE;
            inner.timeout_ms = 5_000;
            self.inner.open(inner).await
        })
    }
}

fn routes() -> Vec<Route> {
    vec![
        Route::new("/lb_other", br#"{"valid":true,"user_name":"other-user"}"#.to_vec()).kind("application/json"),
        Route::new("/lb_valid", br#"{"valid":true,"user_name":"lb-user"}"#.to_vec()).kind("application/json"),
        Route::new("/lb_invalid", br#"{"valid":false}"#.to_vec()).kind("application/json"),
        Route::new("/lb_ok", br#"{"status":"ok"}"#.to_vec()).kind("application/json"),
        Route::new("/lb_unauthorized", Vec::new()).status(401),
        Route::new("/fm_token", br#"{"token":"auth-token-1"}"#.to_vec()).kind("application/json"),
        Route::new(
            "/fm_pending",
            br#"{"error":14,"message":"Unauthorized Token"}"#.to_vec(),
        )
        .kind("application/json"),
        Route::new(
            "/fm_session",
            br#"{"session":{"name":"fm-user","key":"session-key-1"}}"#.to_vec(),
        )
        .kind("application/json"),
        Route::new(
            "/fm_scrobble_ok",
            br#"{"scrobbles":{"@attr":{"accepted":"1","ignored":"0"}}}"#.to_vec(),
        )
        .kind("application/json"),
        Route::new(
            "/fm_revoked",
            br#"{"error":9,"message":"Invalid session key"}"#.to_vec(),
        )
        .kind("application/json"),
        Route::new("/fm_now_playing", br#"{"nowplaying":{}}"#.to_vec()).kind("application/json"),
        Route::new("/fm_bad", Vec::new()).status(404),
        Route::new("/missing", Vec::new()).status(404),
    ]
}

struct Kit {
    rt: Arc<FakeRuntime>,
    platform: Arc<FakePlatform>,
    files: Arc<FakeFiles>,
    audio: Arc<FakeAudio>,
    db: Db,
    state: Arc<Mutex<ServerState>>,
    _fixture: FixtureServer,
}

impl Kit {
    async fn new() -> Self {
        let fixture = FixtureServer::start(routes()).await;
        let rt = FakeRuntime::new();
        let db = rt
            .block_on(Db::open(
                DbConfig {
                    location: DbLocation::Memory,
                    readers: 1,
                },
                rt.clone(),
            ))
            .unwrap();
        let audio = FakeAudio::new(rt.clone());
        Self {
            rt,
            platform: FakePlatform::new(),
            files: FakeFiles::new(),
            audio,
            db,
            state: Arc::new(Mutex::new(ServerState::default())),
            _fixture: fixture,
        }
    }

    fn build(&self, settings: &[(SettingKey, Value)]) -> Engine {
        for (key, value) in settings {
            self.rt
                .block_on(SettingsRepo::new(self.db.clone()).set(key.clone(), value.clone()))
                .unwrap();
        }
        let inner = Net::new(NetConfig::new(), self.rt.clone());
        let transport: Arc<dyn Transport> = Arc::new(FakeTransport {
            state: self.state.clone(),
            base: self._fixture.url(),
            inner,
        });
        let net = Net::new(
            NetConfig {
                transport: Some(transport),
                ..Default::default()
            },
            self.rt.clone(),
        );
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
        self.rt.run_until_idle();
        engine
    }

    fn add_source(&self, name: &str, kind: SourceKind) -> SourceId {
        let config = SourceConfig {
            id: SourceId(0),
            kind,
            name: name.into(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: serde_json::json!({}),
        };
        self.rt
            .block_on(SourceRepo::new(self.db.clone()).add(config, 0))
            .unwrap()
    }

    fn seed(&self, source: SourceId, item: &str, title: &str, duration_ms: u32) -> (TrackId, VersionId) {
        let remote = RemoteTrack {
            item: item.into(),
            title: title.into(),
            artists: vec!["Test Artist".into()],
            album: Some("Test Album".into()),
            album_artist: Some("Test Artist".into()),
            disc_no: Some(1),
            track_no: Some(1),
            year: Some(2026),
            genres: Vec::new(),
            duration_ms,
            format: AudioFormat {
                codec: Codec::Flac,
                sample_rate_hz: Some(44_100),
                bit_depth: Some(16),
                channels: Some(2),
                bitrate_kbps: None,
            },
            size_bytes: Some(1_000),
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
        };
        let keyed = au_library::matching::key_track(source, &remote, None);
        self.rt
            .block_on(LibraryRepo::new(self.db.clone()).upsert(source, vec![keyed]))
            .unwrap();
        let page = self
            .rt
            .block_on(LibraryRepo::new(self.db.clone()).tracks(TrackFilter::All, TrackSort::default(), 0, 500))
            .unwrap();
        for track in page.items {
            for version in &track.versions {
                if version.source == source && version.item == item {
                    return (track.id, version.id);
                }
            }
        }
        panic!("the seeded track was not stored");
    }
}

fn set_state(kit: &Kit, change: impl FnOnce(&mut ServerState)) {
    change(&mut lock(&kit.state));
}

fn requests(kit: &Kit) -> Vec<Seen> {
    lock(&kit.state).seen.clone()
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

fn login_state(engine: &Engine, service: LoginService) -> Option<LoginState> {
    let slice = engine.slices().settings.borrow().clone();
    slice
        .logins
        .iter()
        .find(|entry| entry.service == service)
        .map(|entry| entry.state.clone())
}

async fn login_brainz(kit: &Kit, engine: &Engine, token: &str) {
    engine.dispatch(Intent::Settings(SettingsIntent::Login {
        service: LoginService::ListenBrainz,
        secret: Some(Secret::new(token)),
    }));
    until(kit, 5_000, |_| {
        matches!(
            login_state(engine, LoginService::ListenBrainz),
            Some(LoginState::On { .. })
        )
    })
    .await;
}

async fn login_lastfm(kit: &Kit, engine: &Engine) {
    engine
        .cx(Part::Scrobble)
        .state::<LastFmKeys>()
        .set(Some(LastFmApp::new("test-key", "test-secret")));
    set_state(kit, |state| state.lastfm_approved = true);
    engine.dispatch(Intent::Settings(SettingsIntent::Login {
        service: LoginService::LastFm,
        secret: Some(Secret::new("auth-token-1")),
    }));
    until(kit, 5_000, |_| {
        matches!(login_state(engine, LoginService::LastFm), Some(LoginState::On { .. }))
    })
    .await;
}

fn lb_submits(kit: &Kit) -> Vec<Seen> {
    requests(kit)
        .into_iter()
        .filter(|seen| seen.path() == "/1/submit-listens")
        .collect()
}

fn lb_submits_online(kit: &Kit) -> Vec<Seen> {
    lb_submits(kit).into_iter().filter(|seen| !seen.offline).collect()
}

fn lastfm_method(kit: &Kit, method: &str) -> Vec<Seen> {
    requests(kit)
        .into_iter()
        .filter(|seen| seen.path() == "/2.0/" && seen.params().get("method").map(String::as_str) == Some(method))
        .collect()
}

fn lastfm_scrobbles_online(kit: &Kit) -> Vec<Seen> {
    lastfm_method(kit, "track.scrobble")
        .into_iter()
        .filter(|seen| !seen.offline)
        .collect()
}

fn listen_body(seen: &Seen) -> Value {
    serde_json::from_str(&seen.body).unwrap()
}

fn emit_play(engine: &Engine, play: u64, track: TrackId, version: VersionId, started_at: UnixMs, heard_ms: u32) {
    let cx = engine.cx(Part::Playback);
    cx.emit(Event::PlayStarted {
        play,
        track,
        version,
        at: started_at,
    });
    cx.emit(Event::PlayEnded {
        play,
        track,
        version,
        started_at,
        heard_ms,
        completed: true,
    });
}

#[tokio::test]
async fn seeking_back_does_not_count_twice() {
    let kit = Kit::new().await;
    let engine = kit.build(&[(SettingKey::ScrobbleListenbrainz, Value::Bool(true))]);
    login_brainz(&kit, &engine, "good-token").await;
    let source = kit.add_source("Local", SourceKind::Local);
    let (track, version) = kit.seed(source, "song-a", "Song A", 200_000);

    // Just short of half the song: the position is not what counts.
    emit_play(&engine, 1, track, version, START, 99_999);
    settle(&kit).await;
    assert!(lb_submits(&kit).is_empty(), "below half must not count");

    // Half the song is heard. Going back in it stays the same play: the same end twice is still one scrobble.
    let cx = engine.cx(Part::Playback);
    cx.emit(Event::PlayStarted {
        play: 2,
        track,
        version,
        at: START + 60_000,
    });
    cx.emit(Event::PlayEnded {
        play: 2,
        track,
        version,
        started_at: START + 60_000,
        heard_ms: 100_000,
        completed: true,
    });
    cx.emit(Event::PlayEnded {
        play: 2,
        track,
        version,
        started_at: START + 60_000,
        heard_ms: 160_000,
        completed: true,
    });
    until(&kit, 5_000, |kit| !lb_submits_online(kit).is_empty()).await;
    settle(&kit).await;
    let first = lb_submits_online(&kit);
    assert_eq!(first.len(), 1);
    let body = listen_body(&first[0]);
    assert_eq!(body["listen_type"], "import");
    let payload = body["payload"].as_array().unwrap();
    assert_eq!(payload.len(), 1);
    assert_eq!(payload[0]["listened_at"], (START + 60_000) / 1000);
    assert_eq!(payload[0]["track_metadata"]["track_name"], "Song A");
    assert_eq!(payload[0]["track_metadata"]["artist_name"], "Test Artist");

    // The same song again is a new play and counts again.
    emit_play(&engine, 3, track, version, START + 120_000, 200_000);
    until(&kit, 5_000, |kit| lb_submits_online(kit).len() >= 2).await;
    settle(&kit).await;
    assert_eq!(lb_submits_online(&kit).len(), 2);
}

#[tokio::test]
async fn offline_plays_are_sent_later() {
    let kit = Kit::new().await;
    let engine = kit.build(&[
        (SettingKey::ScrobbleListenbrainz, Value::Bool(true)),
        (SettingKey::ScrobbleLastfm, Value::Bool(true)),
    ]);
    login_brainz(&kit, &engine, "good-token").await;
    login_lastfm(&kit, &engine).await;
    let source = kit.add_source("Local", SourceKind::Local);
    let (track, version) = kit.seed(source, "song-a", "Song A", 200_000);
    set_state(&kit, |state| state.offline = true);

    let base = START - 200_000;
    let count = 120u64;
    let cx = engine.cx(Part::Playback);
    for index in 0..count {
        let play = index + 1;
        let started_at = base + i64::try_from(index).unwrap() * 1_000;
        cx.emit(Event::PlayStarted {
            play,
            track,
            version,
            at: started_at,
        });
        cx.emit(Event::PlayEnded {
            play,
            track,
            version,
            started_at,
            heard_ms: 100_000,
            completed: true,
        });
    }
    until(&kit, 2_000, |kit| {
        let all = requests(kit);
        let offline_lb = all
            .iter()
            .filter(|seen| seen.offline && seen.path() == "/1/submit-listens")
            .count();
        let offline_fm = all
            .iter()
            .filter(|seen| {
                seen.offline
                    && seen.path() == "/2.0/"
                    && seen.params().get("method").map(String::as_str) == Some("track.scrobble")
            })
            .count();
        offline_lb >= 2 && offline_fm >= 3
    })
    .await;
    assert!(lb_submits_online(&kit).is_empty());
    assert!(lastfm_scrobbles_online(&kit).is_empty());

    set_state(&kit, |state| state.offline = false);
    kit.rt.advance_ms(5_000);
    until(&kit, 10_000, |kit| {
        lb_submits_online(kit).len() >= 2 && lastfm_scrobbles_online(kit).len() >= 3
    })
    .await;
    settle(&kit).await;

    let expected: BTreeSet<i64> = (0..count)
        .map(|index| (base + i64::try_from(index).unwrap() * 1_000) / 1000)
        .collect();

    let brainz = lb_submits_online(&kit);
    assert_eq!(brainz.len(), 2);
    let sizes: Vec<usize> = brainz
        .iter()
        .map(|seen| listen_body(seen)["payload"].as_array().unwrap().len())
        .collect();
    assert_eq!(sizes, vec![100, 20]);
    let mut listen_times = BTreeSet::new();
    for seen in &brainz {
        let body = listen_body(seen);
        assert_eq!(body["listen_type"], "import");
        for listen in body["payload"].as_array().unwrap() {
            listen_times.insert(listen["listened_at"].as_i64().unwrap());
        }
    }
    assert_eq!(listen_times, expected, "each listen keeps the time it began");

    let lastfm = lastfm_scrobbles_online(&kit);
    assert_eq!(lastfm.len(), 3);
    let mut fm_sizes = Vec::new();
    let mut fm_times = BTreeSet::new();
    for seen in &lastfm {
        let params = seen.params();
        assert_eq!(params.get("sk").map(String::as_str), Some("session-key-1"));
        assert_eq!(params.get("api_key").map(String::as_str), Some("test-key"));
        assert!(params.get("api_sig").is_some_and(|sig| sig.len() == 32));
        fm_sizes.push(params.keys().filter(|key| key.starts_with("artist[")).count());
        for key in params.keys().filter(|key| key.starts_with("timestamp[")) {
            fm_times.insert(params.get(key).unwrap().parse::<i64>().unwrap());
        }
    }
    assert_eq!(fm_sizes, vec![50, 50, 20]);
    assert_eq!(fm_times, expected, "each scrobble keeps the time it began");
}

#[tokio::test]
async fn live_status_is_opt_in_and_drops_updates_in_private_mode() {
    use au_contracts::engine::PlayStatus;
    let kit = Kit::new().await;
    let engine = kit.build(&[]);
    let source = kit.add_source("Server", SourceKind::Subsonic);
    let provider = Arc::new(
        FakeProvider::with(Vec::new())
            .id(source)
            .capabilities(Capabilities::REPORT),
    );
    engine.cx(Part::Scrobble).providers.put(provider.clone());
    let (id, version) = kit.seed(source, "timeline", "Timeline", 200_000);
    let track = kit.rt.block_on(LibraryRepo::new(kit.db.clone()).track(id)).unwrap();
    let cx = engine.cx(Part::Playback);
    let reports = || {
        provider
            .calls()
            .iter()
            .filter(|s| s.as_str() == "report timeline")
            .count()
    };
    cx.slices.playback.update(|p| {
        p.track = Some(track);
        p.version = Some(version);
        p.play = 1;
        p.status = PlayStatus::Playing;
    });
    settle(&kit).await;
    assert_eq!(reports(), 0);
    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::ServerStatus,
        value: Value::Bool(true),
    }));
    until(&kit, 5000, |_| reports() == 1).await;
    assert_eq!(reports(), 1);
    kit.rt.advance_ms(15_000);
    settle(&kit).await;
    assert_eq!(reports(), 2);
    cx.slices.playback.update(|p| p.status = PlayStatus::Paused);
    settle(&kit).await;
    kit.rt.advance_ms(30_000);
    settle(&kit).await;
    assert_eq!(reports(), 3);
    cx.slices.playback.update(|p| p.status = PlayStatus::Playing);
    settle(&kit).await;
    cx.slices.playback.update(|p| p.status = PlayStatus::Idle);
    settle(&kit).await;
    assert_eq!(reports(), 5);
    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::PrivacyOfflineOnly,
        value: Value::Bool(true),
    }));
    until(&kit, 5000, |_| engine.slices().settings.borrow().privacy_offline_only()).await;
    cx.slices.playback.update(|p| p.status = PlayStatus::Playing);
    settle(&kit).await;
    assert_eq!(reports(), 5);
}

#[tokio::test]
async fn server_track_is_not_scrobbled_twice() {
    let kit = Kit::new().await;
    let engine = kit.build(&[
        (SettingKey::ScrobbleListenbrainz, Value::Bool(true)),
        (SettingKey::ScrobbleLastfm, Value::Bool(false)),
    ]);
    let source = kit.add_source("Server", SourceKind::Subsonic);
    let provider = Arc::new(
        FakeProvider::with(Vec::new())
            .id(source)
            .capabilities(Capabilities::REPORT),
    );
    let as_provider: Arc<dyn MediaProvider> = provider.clone();
    engine.cx(Part::Scrobble).providers.put(as_provider);
    let (track, version) = kit.seed(source, "server-song", "Server Song", 200_000);
    login_brainz(&kit, &engine, "good-token").await;
    login_lastfm(&kit, &engine).await;

    emit_play(&engine, 1, track, version, START, 100_000);
    until(&kit, 5_000, |kit| {
        provider
            .calls()
            .iter()
            .any(|call| call.as_str() == "report server-song")
            && !lb_submits_online(kit).is_empty()
    })
    .await;
    settle(&kit).await;

    let reports = provider
        .calls()
        .into_iter()
        .filter(|call| call.as_str() == "report server-song")
        .count();
    assert_eq!(reports, 1, "the source received the play once");
    assert_eq!(lb_submits_online(&kit).len(), 1);
    assert!(
        lastfm_scrobbles_online(&kit).is_empty(),
        "our Last.fm is off while the server forwards to Last.fm itself"
    );
}

#[tokio::test]
async fn a_slow_refusal_still_waits_for_retry_after() {
    let kit = Kit::new().await;
    let source = kit.add_source("Server", SourceKind::Subsonic);
    let (track, version) = kit.seed(source, "song", "Song", 200_000);
    let engine = kit.build(&[]);
    let provider = Arc::new(
        FakeProvider::with(Vec::new())
            .id(source)
            .capabilities(Capabilities::REPORT)
            .latency(kit.rt.clone(), 7_000),
    );
    provider.fail_next(CoreError::new(
        ErrorCode::RateLimited {
            retry_after_ms: Some(12_000),
        },
        "wait before reporting again",
    ));
    let cx = engine.cx(Part::Playback);
    cx.providers.put(provider.clone());
    cx.emit(Event::PlayEnded {
        play: 1,
        track,
        version,
        started_at: START,
        heard_ms: 100_000,
        completed: true,
    });
    until(&kit, 5_000, |_| !provider.calls().is_empty()).await;
    assert_eq!(provider.calls(), ["report song"]);
    kit.rt.advance_ms(18_999);
    settle(&kit).await;
    assert_eq!(provider.calls(), ["report song"]);
    kit.rt.advance_ms(1);
    until(&kit, 1_000, |_| provider.calls().len() == 2).await;
    assert_eq!(provider.calls(), ["report song", "report song"]);
}

#[tokio::test]
async fn a_play_waits_for_its_server() {
    let kit = Kit::new().await;
    let source = kit.add_source("Server", SourceKind::Subsonic);
    let play = au_scrobble::ServerPlay {
        play: 1,
        source,
        item: "server-song".into(),
        started_at: START,
        heard_ms: 100_000,
        duration_ms: 200_000,
    };
    kit.rt
        .block_on(au_scrobble::Queue::new(kit.db.clone()).push_server(play, START))
        .unwrap();

    // After a start the play is found before its source is there.
    let engine = kit.build(&[]);
    settle(&kit).await;
    let provider = Arc::new(
        FakeProvider::with(Vec::new())
            .id(source)
            .capabilities(Capabilities::REPORT),
    );
    let as_provider: Arc<dyn MediaProvider> = provider.clone();
    engine.cx(Part::Scrobble).providers.put(as_provider);
    kit.rt.advance_ms(6_000);
    until(&kit, 5_000, |_| !provider.calls().is_empty()).await;
    assert_eq!(provider.calls(), ["report server-song"]);
}

#[tokio::test]
async fn lastfm_browser_login() {
    let kit = Kit::new().await;
    let engine = kit.build(&[]);
    engine
        .cx(Part::Scrobble)
        .state::<LastFmKeys>()
        .set(Some(LastFmApp::new("test-key", "test-secret")));
    engine.dispatch(Intent::Settings(SettingsIntent::Login {
        service: LoginService::LastFm,
        secret: None,
    }));
    until(&kit, 5_000, |_| {
        matches!(
            login_state(&engine, LoginService::LastFm),
            Some(LoginState::Waiting { .. })
        )
    })
    .await;
    let waiting = match login_state(&engine, LoginService::LastFm) {
        Some(LoginState::Waiting { url }) => url,
        other => panic!("expected waiting, got {other:?}"),
    };
    let request = kit.rt.block_on(engine.next_request());
    match request {
        UiRequest::Browse { url, ask } => {
            assert!(!ask);
            assert_eq!(url, waiting);
            let text = url.expose();
            assert!(text.starts_with("https://www.last.fm/api/auth/?"));
            assert!(text.contains("api_key=test-key"));
            assert!(text.contains("token=auth-token-1"));
        }
        other => panic!("unexpected request {other:?}"),
    }

    let token_calls = lastfm_method(&kit, "auth.getToken");
    assert_eq!(token_calls.len(), 1);
    let params = token_calls[0].params();
    assert_eq!(params.get("api_key").map(String::as_str), Some("test-key"));
    let sent_sig = params.get("api_sig").cloned().unwrap_or_default();
    assert_eq!(sent_sig.len(), 32);
    let signed: BTreeMap<String, String> = params
        .into_iter()
        .filter(|(name, _)| name != "api_sig" && name != "format")
        .collect();
    assert_eq!(sent_sig, au_scrobble::lastfm_signature(&signed, "test-secret"));

    // Not agreed yet: the poll finds the token still pending and stays waiting.
    kit.rt.advance_ms(2_500);
    until(&kit, 5_000, |kit| !lastfm_method(kit, "auth.getSession").is_empty()).await;
    settle(&kit).await;
    assert!(matches!(
        login_state(&engine, LoginService::LastFm),
        Some(LoginState::Waiting { .. })
    ));

    // Once the user agrees, it becomes On by itself.
    set_state(&kit, |state| state.lastfm_approved = true);
    kit.rt.advance_ms(3_000);
    until(&kit, 5_000, |_| {
        matches!(
            login_state(&engine, LoginService::LastFm),
            Some(LoginState::On { ref name }) if name == "fm-user"
        )
    })
    .await;
    let secrets: Arc<dyn SecretStore> = kit.platform.secrets();
    assert!(kit.rt.block_on(secrets.get("login:lastfm")).unwrap().is_some());
    assert!(matches!(
        login_state(&engine, LoginService::LastFm),
        Some(LoginState::On { ref name }) if name == "fm-user"
    ));
}

#[tokio::test]
async fn invalid_token_pauses_service_and_asks() {
    let kit = Kit::new().await;
    let engine = kit.build(&[(SettingKey::ScrobbleListenbrainz, Value::Bool(true))]);
    login_brainz(&kit, &engine, "good-token").await;
    let source = kit.add_source("Local", SourceKind::Local);
    let (track, version) = kit.seed(source, "song-a", "Song A", 200_000);
    set_state(&kit, |state| state.lb_revoked = true);

    emit_play(&engine, 1, track, version, START, 100_000);
    until(&kit, 5_000, |_| {
        matches!(
            login_state(&engine, LoginService::ListenBrainz),
            Some(LoginState::Failed { .. })
        )
    })
    .await;
    settle(&kit).await;
    match login_state(&engine, LoginService::ListenBrainz) {
        Some(LoginState::Failed { error }) => assert_eq!(error.code, ErrorCode::Unauthorized),
        other => panic!("expected a refused login, got {other:?}"),
    }
    let alert = kit.rt.block_on(engine.next_notice());
    assert_eq!(alert.key, "scrobble.login-again");
    assert_eq!(alert.args.get("service").map(String::as_str), Some("ListenBrainz"));
    assert_eq!(lb_submits(&kit).len(), 1);
    let secrets: Arc<dyn SecretStore> = kit.platform.secrets();
    assert!(kit.rt.block_on(secrets.get("login:listenbrainz")).unwrap().is_none());

    // It stays paused and keeps the queued listen until the user signs in again.
    kit.rt.advance_ms(60_000);
    settle(&kit).await;
    assert_eq!(lb_submits(&kit).len(), 1);

    set_state(&kit, |state| state.lb_revoked = false);
    emit_play(&engine, 2, track, version, START + 200_000, 100_000);
    settle(&kit).await;
    login_brainz(&kit, &engine, "other-token").await;
    kit.rt.advance_ms(60_000);
    settle(&kit).await;
    assert_eq!(
        lb_submits(&kit).len(),
        1,
        "another account cannot drain the refused account's plays"
    );
    engine.dispatch(Intent::Settings(SettingsIntent::Logout {
        service: LoginService::ListenBrainz,
    }));
    until(&kit, 5_000, |_| {
        matches!(login_state(&engine, LoginService::ListenBrainz), Some(LoginState::Off))
    })
    .await;
    login_brainz(&kit, &engine, "good-token").await;
    until(&kit, 5_000, |kit| lb_submits(kit).len() >= 2).await;
    settle(&kit).await;
    assert_eq!(lb_submits(&kit).len(), 2);
    assert_eq!(
        listen_body(&lb_submits(&kit)[1])["payload"].as_array().unwrap().len(),
        1,
        "signed-out plays are excluded"
    );
    assert!(matches!(
        login_state(&engine, LoginService::ListenBrainz),
        Some(LoginState::On { .. })
    ));
}

#[tokio::test]
async fn skipping_does_not_leave_a_timer_for_every_play() {
    let kit = Kit::new().await;
    let engine = kit.build(&[(SettingKey::ScrobbleListenbrainz, Value::Bool(true))]);
    login_brainz(&kit, &engine, "good-token").await;
    let source = kit.add_source("Local", SourceKind::Local);
    let (track, version) = kit.seed(source, "song-a", "Song A", 200_000);
    let tasks = || {
        kit.rt
            .tasks()
            .into_iter()
            .filter(|name| *name == Part::Scrobble.name())
            .count()
    };
    let before = tasks();
    for play in 1..=20 {
        emit_play(&engine, play, track, version, START, 0);
    }
    settle(&kit).await;
    assert_eq!(tasks(), before);
    kit.rt.advance_ms(5_000);
    settle(&kit).await;
    assert!(lb_submits(&kit).is_empty());
}

#[tokio::test]
async fn now_playing_after_five_seconds_is_never_queued() {
    let kit = Kit::new().await;
    let engine = kit.build(&[(SettingKey::ScrobbleListenbrainz, Value::Bool(true))]);
    login_brainz(&kit, &engine, "good-token").await;
    let source = kit.add_source("Local", SourceKind::Local);
    let (track, version) = kit.seed(source, "song-a", "Song A", 200_000);
    engine.cx(Part::Playback).emit(Event::PlayStarted {
        play: 1,
        track,
        version,
        at: START,
    });
    settle(&kit).await;
    kit.rt.advance_ms(4_900);
    settle(&kit).await;
    assert!(lb_submits(&kit).is_empty(), "nothing goes out before five seconds");

    kit.rt.advance_ms(100);
    until(&kit, 2_000, |kit| !lb_submits(kit).is_empty()).await;
    settle(&kit).await;
    let submits = lb_submits(&kit);
    assert_eq!(submits.len(), 1);
    let body = listen_body(&submits[0]);
    assert_eq!(body["listen_type"], "playing_now");
    let payload = body["payload"].as_array().unwrap();
    assert_eq!(payload.len(), 1);
    assert!(payload[0].get("listened_at").is_none());
    assert_eq!(payload[0]["track_metadata"]["track_name"], "Song A");

    let outbox = OutboxRepo::new(kit.db.clone());
    let queued = kit
        .rt
        .block_on(outbox.due(LISTENBRAINZ_LANE, UnixMs::MAX, 100))
        .unwrap();
    assert!(queued.is_empty(), "now playing is never queued");
    let queued_fm = kit.rt.block_on(outbox.due(LASTFM_LANE, UnixMs::MAX, 100)).unwrap();
    assert!(queued_fm.is_empty());
}

#[tokio::test]
async fn offline_setting_blocks_transport_at_startup_and_after_changes() {
    use au_contracts::platform::Service;
    let kit = Kit::new().await;
    let engine = kit.build(&[(SettingKey::PrivacyOfflineOnly, Value::Bool(true))]);
    until(&kit, 5000, |_| engine.slices().settings.borrow().privacy_offline_only()).await;
    let cx = engine.cx(Part::Scrobble);
    let attempts = || {
        requests(&kit)
            .into_iter()
            .filter(|r| r.url.path() == "/1/validate-token")
            .count()
    };
    let send = || async {
        let url = Url::parse("https://api.listenbrainz.org/1/validate-token").unwrap();
        let mut request = Request::get(url, Service::ListenBrainz);
        request.retry = Retry::NONE;
        cx.net().unwrap().send(request).await
    };
    assert_eq!(send().await.err().unwrap().code, ErrorCode::PermissionDenied);
    assert!(requests(&kit).is_empty());
    engine.dispatch(Intent::Settings(SettingsIntent::Reset {
        key: SettingKey::PrivacyOfflineOnly,
    }));
    until(&kit, 5000, |_| {
        !engine.slices().settings.borrow().privacy_offline_only()
    })
    .await;
    send().await.unwrap();
    assert_eq!(attempts(), 1);
    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::PrivacyOfflineOnly,
        value: Value::Bool(true),
    }));
    until(&kit, 5000, |_| engine.slices().settings.borrow().privacy_offline_only()).await;
    assert_eq!(send().await.err().unwrap().code, ErrorCode::PermissionDenied);
    assert_eq!(attempts(), 1);
}

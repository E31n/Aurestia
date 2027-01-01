//! Lyrics of the playing song and the song after it.
#![cfg(test)]

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::engine::{
    EngineApi, Intent, ItemOrigin, LyricsIntent, LyricsSlice, PlayStatus, QueueItem, SettingKey, SettingsIntent,
    TrackFilter, TrackSort,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::lyrics::{LyricLayers, LyricsFormat, LyricsLayer, LyricsOrigin, LyricsState, RawLyrics, SyncLevel};
use au_contracts::model::{AudioFormat, Codec, ReplayGain, Track};
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, RemoteTrack, ScanSink, SourceConfig, SourceKind, StreamRequest, StreamSource,
    SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};
use au_engine::spine::Part;
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_net::http::{BodyStream, Net, NetConfig, Request, Retry, Transport, TransportRequest};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::settings::SettingsRepo;
use au_store::sources::SourceRepo;
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeRuntime, FixtureServer, Route, START};
use serde_json::{Value, json};
use url::Url;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn word_lyrics(text: &str) -> Vec<RawLyrics> {
    vec![RawLyrics {
        format: LyricsFormat::EnhancedLrc,
        lang: Some("en".into()),
        body: format!("[00:01.00]<00:01.00>made <00:01.50>up <00:02.00>{text}"),
        layer: LyricsLayer::Main,
    }]
}

fn plain_lyrics(text: &str) -> Vec<RawLyrics> {
    vec![RawLyrics {
        format: LyricsFormat::Plain,
        lang: None,
        body: text.into(),
        layer: LyricsLayer::Main,
    }]
}

#[derive(Clone)]
struct Reply {
    delay_ms: u64,
    lyrics: Result<Vec<RawLyrics>, CoreError>,
}

impl Reply {
    fn ok(delay_ms: u64, lyrics: Vec<RawLyrics>) -> Self {
        Self {
            delay_ms,
            lyrics: Ok(lyrics),
        }
    }
}

#[derive(Default)]
struct ProviderState {
    replies: BTreeMap<String, VecDeque<Reply>>,
    paths: BTreeMap<String, String>,
    calls: Vec<String>,
}

struct TestProvider {
    source: SourceId,
    kind: SourceKind,
    rt: Arc<FakeRuntime>,
    state: Arc<Mutex<ProviderState>>,
}

impl TestProvider {
    fn new(source: SourceId, kind: SourceKind, rt: Arc<FakeRuntime>) -> Arc<Self> {
        Arc::new(Self {
            source,
            kind,
            rt,
            state: Arc::default(),
        })
    }

    fn reply(&self, item: &str, reply: Reply) {
        let mut state = lock(&self.state);
        state.replies.entry(item.into()).or_default().push_back(reply);
    }

    fn path(&self, item: &str, path: &str) {
        lock(&self.state).paths.insert(item.into(), path.into());
    }

    fn calls_for(&self, item: &str) -> usize {
        lock(&self.state)
            .calls
            .iter()
            .filter(|call| call.as_str() == item)
            .count()
    }
}

fn not_used<'a, T: 'a>() -> BoxFut<'a, Result<T, CoreError>> {
    Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "not used")) })
}

impl MediaProvider for TestProvider {
    fn source(&self) -> SourceId {
        self.source
    }

    fn kind(&self) -> SourceKind {
        self.kind
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::LYRICS | Capabilities::WORD_LYRICS
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        not_used()
    }

    fn scan<'a>(&'a self, _: Option<SyncCursor>, _: &'a mut dyn ScanSink) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        not_used()
    }

    fn resolve<'a>(&'a self, item: &'a str, _: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        let path = lock(&self.state).paths.get(item).cloned();
        Box::pin(async move {
            match path {
                Some(path) => Ok(StreamSource::File { path }),
                None => Err(CoreError::new(ErrorCode::Unsupported, "no test path")),
            }
        })
    }

    fn lyrics<'a>(&'a self, item: &'a str) -> BoxFut<'a, Result<Vec<RawLyrics>, CoreError>> {
        let state = self.state.clone();
        let rt = self.rt.clone();
        let item = item.to_owned();
        Box::pin(async move {
            let reply = {
                let mut guard = lock(&state);
                guard.calls.push(item.clone());
                guard.replies.get_mut(&item).and_then(VecDeque::pop_front)
            };
            let Some(reply) = reply else {
                return Err(CoreError::new(ErrorCode::NotFound, "no test lyrics were prepared"));
            };
            if reply.delay_ms > 0 {
                rt.sleep_ms(reply.delay_ms).await;
            }
            reply.lyrics
        })
    }
}

/// Sends lrclib's first search to one fixture and every later one to another.
struct SearchTransport {
    first: Arc<Net>,
    second: Arc<Net>,
    first_url: String,
    second_url: String,
    search_calls: Arc<AtomicUsize>,
}

impl Transport for SearchTransport {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        let search = request.url.path() == "/api/search";
        let index = if search {
            self.search_calls.fetch_add(1, Ordering::SeqCst)
        } else {
            0
        };
        let (net, base) = if index == 0 {
            (self.first.clone(), self.first_url.clone())
        } else {
            (self.second.clone(), self.second_url.clone())
        };
        let path = request.url.path().to_owned();
        let query = request.url.query().map(str::to_owned);
        let service = request.service.clone();
        Box::pin(async move {
            let target = match query {
                Some(query) => format!("{base}{path}?{query}"),
                None => format!("{base}{path}"),
            };
            let url = Url::parse(&target).map_err(|_| CoreError::new(ErrorCode::Internal, "invalid test address"))?;
            let mut inner = Request::get(url, service);
            inner.retry = Retry::NONE;
            inner.timeout_ms = 5_000;
            net.open(inner).await
        })
    }
}

fn search_routes(search: &Value) -> Vec<Route> {
    vec![
        Route::new("/api/get", Vec::new()).status(404),
        Route::new("/api/search", serde_json::to_vec(search).unwrap()).kind("application/json"),
    ]
}

struct Kit {
    rt: Arc<FakeRuntime>,
    platform: Arc<FakePlatform>,
    files: Arc<FakeFiles>,
    audio: Arc<FakeAudio>,
    db: Db,
    source: SourceId,
    first_url: String,
    second_url: String,
    search_calls: Arc<AtomicUsize>,
    _first: FixtureServer,
    _second: FixtureServer,
}

impl Kit {
    async fn new() -> Self {
        Self::with_search(json!([]), json!([])).await
    }

    async fn with_search(first: Value, second: Value) -> Self {
        let first_server = FixtureServer::start(search_routes(&first)).await;
        let second_server = FixtureServer::start(search_routes(&second)).await;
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
        let config = SourceConfig {
            id: SourceId(0),
            kind: SourceKind::Subsonic,
            name: "Lyrics".into(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: json!({}),
        };
        let source = rt.block_on(SourceRepo::new(db.clone()).add(config, 0)).unwrap();
        Self {
            rt,
            platform: FakePlatform::new(),
            files: FakeFiles::new(),
            audio,
            db,
            source,
            first_url: first_server.url(),
            second_url: second_server.url(),
            search_calls: Arc::new(AtomicUsize::new(0)),
            _first: first_server,
            _second: second_server,
        }
    }

    fn engine(&self, providers: &[Arc<TestProvider>]) -> Engine {
        let first = Net::new(NetConfig::new(), self.rt.clone());
        let second = Net::new(NetConfig::new(), self.rt.clone());
        let transport: Arc<dyn Transport> = Arc::new(SearchTransport {
            first,
            second,
            first_url: self.first_url.clone(),
            second_url: self.second_url.clone(),
            search_calls: self.search_calls.clone(),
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
        for provider in providers {
            let provider: Arc<dyn MediaProvider> = provider.clone();
            engine.cx(Part::Lyrics).providers.put(provider);
        }
        self.rt.block_on(engine.ready());
        engine
    }

    async fn restart(&self, engine: Engine, provider: Arc<TestProvider>) -> Engine {
        // FakeRuntime drives shutdown and startup synchronously. A cooperative yield to
        // the outer Tokio task cannot wake its inner executor in the middle of a restart.
        tokio::task::unconstrained(async {
            self.rt.block_on(engine.shutdown());
            drop(engine);
            self.engine(&[provider])
        })
        .await
    }

    fn seed(&self, source: SourceId, item: &str, title: &str, duration_ms: u32, track_no: u16) -> Track {
        let remote = RemoteTrack {
            item: item.into(),
            title: title.into(),
            artists: vec!["Test Artist".into()],
            album: Some("Test Album".into()),
            album_artist: Some("Test Artist".into()),
            disc_no: Some(1),
            track_no: Some(track_no),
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
        page.items
            .into_iter()
            .find(|track| {
                track
                    .versions
                    .iter()
                    .any(|version| version.source == source && version.item == item)
            })
            .expect("the seeded track was stored")
    }
}

fn lyrics(engine: &Engine) -> LyricsSlice {
    (**engine.slices().lyrics.borrow()).clone()
}

async fn settle(kit: &Kit) {
    for _ in 0..32 {
        kit.rt.run_until_idle();
        tokio::task::yield_now().await;
    }
    kit.rt.run_until_idle();
}

async fn until(kit: &Kit, mut done: impl FnMut() -> bool) {
    for _ in 0..200 {
        settle(kit).await;
        if done() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    panic!("the lyrics did not reach the wanted state");
}

async fn play(kit: &Kit, engine: &Engine, song: Option<Track>) {
    let mono = kit.rt.mono_ms();
    engine.cx(Part::Playback).slices.playback.update(|slice| {
        slice.play += 1;
        slice.status = if song.is_some() {
            PlayStatus::Playing
        } else {
            PlayStatus::Idle
        };
        slice.duration_ms = song.as_ref().map_or(0, |track| track.duration_ms);
        slice.position_ms = 0;
        slice.at_mono_ms = mono;
        slice.track = song;
    });
    settle(kit).await;
}

async fn dispatch(kit: &Kit, engine: &Engine, intent: Intent) {
    engine.dispatch(intent);
    settle(kit).await;
}

#[tokio::test]
async fn next_song_is_prepared() {
    let kit = Kit::new().await;
    let provider = TestProvider::new(kit.source, SourceKind::Subsonic, kit.rt.clone());
    provider.reply("first", Reply::ok(0, word_lyrics("first")));
    provider.reply("second", Reply::ok(0, word_lyrics("second")));
    let first = kit.seed(kit.source, "first", "First Song", 200_000, 1);
    let second = kit.seed(kit.source, "second", "Second Song", 200_000, 2);
    let engine = kit.engine(std::slice::from_ref(&provider));

    play(&kit, &engine, Some(first)).await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    assert_eq!(
        lyrics(&engine).doc.as_ref().expect("first lyrics").lines[0].text,
        "made up first"
    );

    let next = QueueItem {
        ordinal: 7,
        track: second.id,
        title: second.title.clone(),
        artist: "Test Artist".into(),
        cover: None,
        duration_ms: second.duration_ms,
        origin: ItemOrigin::Context,
    };
    engine.cx(Part::Playback).slices.queue.update(|queue| {
        queue.next = vec![next];
    });
    settle(&kit).await;

    kit.rt.advance_ms(179_000);
    settle(&kit).await;
    assert_eq!(provider.calls_for("second"), 0, "the next song was looked up too early");

    kit.rt.advance_ms(1_000);
    until(&kit, || provider.calls_for("second") == 1).await;
    assert_eq!(
        provider.calls_for("second"),
        1,
        "the next song was looked up 20 s before the end"
    );

    play(&kit, &engine, Some(second)).await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    assert_eq!(
        lyrics(&engine).doc.as_ref().expect("second lyrics").lines[0].text,
        "made up second"
    );
    assert_eq!(provider.calls_for("second"), 1, "the next song needed no second lookup");
}

/// The search on the internet needs the length, so it waits until the player has opened the song.
#[tokio::test]
async fn a_song_without_a_length_waits_for_it() {
    let kit = Kit::new().await;
    let provider = TestProvider::new(kit.source, SourceKind::Subsonic, kit.rt.clone());
    provider.reply("open", Reply::ok(0, word_lyrics("open")));
    provider.reply("closed", Reply::ok(0, word_lyrics("closed")));
    let open = kit.seed(kit.source, "open", "Open Song", 0, 1);
    let closed = kit.seed(kit.source, "closed", "Closed Song", 0, 2);
    let engine = kit.engine(std::slice::from_ref(&provider));

    play(&kit, &engine, Some(open)).await;
    assert_eq!(lyrics(&engine).state, LyricsState::Loading);
    assert_eq!(provider.calls_for("open"), 0);
    let playback = |ms| {
        engine
            .cx(Part::Playback)
            .slices
            .playback
            .update(|slice| slice.duration_ms = ms)
    };
    playback(215_000);
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;

    // One that nobody opens is looked up all the same.
    play(&kit, &engine, Some(closed)).await;
    assert_eq!(provider.calls_for("closed"), 0);
    kit.rt.advance_ms(5_000);
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
}

#[tokio::test]
async fn late_answer_is_dropped() {
    let kit = Kit::new().await;
    let provider = TestProvider::new(kit.source, SourceKind::Subsonic, kit.rt.clone());
    provider.reply("slow", Reply::ok(1_000, word_lyrics("stale")));
    provider.reply("slow", Reply::ok(0, word_lyrics("fresh")));
    let song = kit.seed(kit.source, "slow", "Slow Song", 200_000, 1);
    let engine = kit.engine(&[provider]);

    play(&kit, &engine, Some(song.clone())).await;
    assert_eq!(lyrics(&engine).state, LyricsState::Loading);
    assert_eq!(lyrics(&engine).track, Some(song.id));

    // The same song starts again: a new `play`, not only a new track id.
    play(&kit, &engine, Some(song)).await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    assert_eq!(
        lyrics(&engine).doc.as_ref().expect("fresh lyrics").lines[0].text,
        "made up fresh"
    );

    kit.rt.advance_ms(1_000);
    settle(&kit).await;
    assert_eq!(lyrics(&engine).state, LyricsState::Ready);
    assert_eq!(
        lyrics(&engine).doc.as_ref().expect("still fresh").lines[0].text,
        "made up fresh",
        "an answer for an older play never appears"
    );
}

#[tokio::test]
async fn readings_only_when_shown() {
    let kit = Kit::new().await;
    let provider = TestProvider::new(kit.source, SourceKind::Subsonic, kit.rt.clone());
    provider.reply("song", Reply::ok(0, word_lyrics("line")));
    let song = kit.seed(kit.source, "song", "Plain Song", 200_000, 1);
    let engine = kit.engine(std::slice::from_ref(&provider));

    play(&kit, &engine, Some(song)).await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    assert_eq!(lyrics(&engine).layers, LyricLayers::default());
    let doc = lyrics(&engine).doc.expect("lyrics");
    assert!(
        doc.lines
            .iter()
            .all(|line| { line.ruby.is_empty() && line.romanized.is_none() && line.translation.is_none() })
    );

    let chosen = LyricLayers {
        reading: false,
        romanized: true,
        translation: true,
    };
    dispatch(
        &kit,
        &engine,
        Intent::Lyrics(LyricsIntent::SetLayers { layers: chosen }),
    )
    .await;
    assert_eq!(lyrics(&engine).layers, chosen);
    assert_eq!(engine.slices().settings.borrow().lyrics_layers(), chosen);
    let stored = kit
        .rt
        .block_on(SettingsRepo::new(kit.db.clone()).get(SettingKey::LyricsLayers))
        .unwrap();
    assert_eq!(serde_json::from_value::<LyricLayers>(stored).unwrap(), chosen);
    let doc = lyrics(&engine).doc.expect("lyrics");
    assert!(
        doc.lines
            .iter()
            .all(|line| line.ruby.is_empty() && line.romanized.is_none() && line.translation.is_none()),
        "a layer nobody can fill yet stays absent"
    );

    let restarted = kit.restart(engine, provider).await;
    settle(&kit).await;
    assert_eq!(lyrics(&restarted).layers, chosen);
    dispatch(
        &kit,
        &restarted,
        Intent::Settings(SettingsIntent::Reset {
            key: SettingKey::LyricsLayers,
        }),
    )
    .await;
    assert_eq!(lyrics(&restarted).layers, LyricLayers::default());
}

#[tokio::test]
async fn offset_is_remembered_per_song() {
    let kit = Kit::new().await;
    let provider = TestProvider::new(kit.source, SourceKind::Subsonic, kit.rt.clone());
    provider.reply("one", Reply::ok(0, word_lyrics("one")));
    provider.reply("two", Reply::ok(0, word_lyrics("two")));
    let one = kit.seed(kit.source, "one", "First Song", 200_000, 1);
    let two = kit.seed(kit.source, "two", "Second Song", 200_000, 2);
    let engine = kit.engine(std::slice::from_ref(&provider));

    play(&kit, &engine, Some(one.clone())).await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    dispatch(&kit, &engine, Intent::Lyrics(LyricsIntent::SetOffset { ms: 350 })).await;
    until(&kit, || lyrics(&engine).offset_ms == 350).await;
    assert_eq!(lyrics(&engine).offset_ms, 350);

    let adjust = LyricsIntent::SetTiming {
        track: one.id,
        key: lyrics(&engine).timing_key.unwrap(),
        offset_ms: 350,
        drift_percent: 25,
    };
    dispatch(&kit, &engine, Intent::Lyrics(adjust)).await;
    until(&kit, || lyrics(&engine).drift_percent == 25).await;
    assert_eq!(lyrics(&engine).doc.unwrap().lines[0].words[1].start_ms, 1_200);
    dispatch(&kit, &engine, Intent::Lyrics(LyricsIntent::SetOffset { ms: 250 })).await;
    until(&kit, || lyrics(&engine).offset_ms == 250).await;
    assert_eq!(lyrics(&engine).drift_percent, 25);
    dispatch(&kit, &engine, Intent::Lyrics(LyricsIntent::SetOffset { ms: 350 })).await;
    until(&kit, || lyrics(&engine).offset_ms == 350).await;

    play(&kit, &engine, Some(two.clone())).await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    assert_eq!(lyrics(&engine).track, Some(two.id));
    assert_eq!(lyrics(&engine).offset_ms, 0);
    assert_eq!(lyrics(&engine).drift_percent, 0);

    play(&kit, &engine, Some(one.clone())).await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    assert_eq!(lyrics(&engine).offset_ms, 350);

    let restarted = kit.restart(engine, provider).await;
    play(&kit, &restarted, Some(one)).await;
    until(&kit, || lyrics(&restarted).state == LyricsState::Ready).await;
    assert_eq!(lyrics(&restarted).offset_ms, 350);
    assert_eq!(lyrics(&restarted).drift_percent, 25);
    assert_eq!(lyrics(&restarted).doc.unwrap().lines[0].start_ms, 800);
}

#[tokio::test]
async fn timing_follows_the_exact_version_and_resets_both_controls() {
    let kit = Kit::new().await;
    let provider = TestProvider::new(kit.source, SourceKind::Subsonic, kit.rt.clone());
    provider.reply("one", Reply::ok(0, word_lyrics("one")));
    let song = kit.seed(kit.source, "one", "First Song", 200_000, 1);
    let engine = kit.engine(&[provider]);
    play(&kit, &engine, Some(song.clone())).await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    let paste = |body: &str| {
        Intent::Lyrics(LyricsIntent::SetTrackText {
            track: song.id,
            body: body.to_owned(),
        })
    };
    let first = "[00:03.01]first\n[00:06.01]second";
    dispatch(&kit, &engine, paste(first)).await;
    until(&kit, || {
        lyrics(&engine).doc.is_some_and(|doc| doc.origin == LyricsOrigin::User)
    })
    .await;
    let original = lyrics(&engine).doc.unwrap();
    let key = lyrics(&engine).timing_key.unwrap();
    // A delayed Remove from another editor cannot clear the current song.
    let stale = kit.seed(kit.source, "stale", "Earlier Song", 200_000, 2);
    dispatch(
        &kit,
        &engine,
        Intent::Lyrics(LyricsIntent::SetTrackText {
            track: stale.id,
            body: String::new(),
        }),
    )
    .await;
    assert_eq!(lyrics(&engine).doc.as_ref(), Some(&original));
    let adjust = |offset_ms, drift_percent| {
        Intent::Lyrics(LyricsIntent::SetTiming {
            track: song.id,
            key: key.clone(),
            offset_ms,
            drift_percent,
        })
    };
    dispatch(&kit, &engine, adjust(-200, 50)).await;
    until(&kit, || lyrics(&engine).drift_percent == 50).await;
    assert_eq!(lyrics(&engine).doc.unwrap().lines[0].start_ms, 2_007);
    dispatch(&kit, &engine, paste("[00:04.01]first\n[00:07.01]second")).await;
    until(&kit, || {
        lyrics(&engine).timing_key.as_ref().is_some_and(|other| other != &key)
    })
    .await;
    dispatch(&kit, &engine, adjust(300, -25)).await;
    assert_eq!((lyrics(&engine).offset_ms, lyrics(&engine).drift_percent), (0, 0));
    dispatch(&kit, &engine, paste(first)).await;
    until(&kit, || lyrics(&engine).timing_key.as_ref() == Some(&key)).await;
    assert_eq!((lyrics(&engine).offset_ms, lyrics(&engine).drift_percent), (-200, 50));
    dispatch(&kit, &engine, adjust(0, 0)).await;
    until(&kit, || lyrics(&engine).drift_percent == 0).await;
    assert_eq!(lyrics(&engine).doc.unwrap(), original);
    dispatch(&kit, &engine, Intent::Lyrics(LyricsIntent::Refetch)).await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    assert_eq!((lyrics(&engine).offset_ms, lyrics(&engine).drift_percent), (0, 0));
}

fn search_hit(plain: &str) -> Value {
    json!({
        "trackName": "Invented Title",
        "artistName": "Test Artist",
        "duration": 180,
        "plainLyrics": plain,
    })
}

#[tokio::test]
async fn manual_online_search_keeps_embedded_lyrics_selectable() {
    let hit = search_hit("alternate test text");
    let kit = Kit::with_search(json!([hit]), json!([])).await;
    let provider = TestProvider::new(kit.source, SourceKind::Local, kit.rt.clone());
    provider.reply("local", Reply::ok(0, plain_lyrics("local test text")));
    let song = kit.seed(kit.source, "local", "First Song", 180_000, 1);
    let engine = kit.engine(&[provider]);
    play(&kit, &engine, Some(song)).await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    assert!(
        kit._first
            .requests()
            .iter()
            .all(|r| !r.target.starts_with("/api/get") && !r.target.starts_with("/api/search")),
        "unexpected automatic lyrics requests: {:?}",
        kit._first
            .requests()
            .iter()
            .map(|r| r.target.split('?').next())
            .collect::<Vec<_>>()
    );
    let local = lyrics(&engine).choices[0].key.clone();
    dispatch(
        &kit,
        &engine,
        Intent::Lyrics(LyricsIntent::Search {
            artist: "Test Artist".into(),
            title: "First Song".into(),
        }),
    )
    .await;
    until(&kit, || lyrics(&engine).choices.len() == 2).await;
    let found = lyrics(&engine);
    assert_eq!(found.doc.unwrap().origin, LyricsOrigin::Embedded);
    let online = found.choices[1].key.clone();
    for (key, origin) in [(online, LyricsOrigin::Lrclib), (local, LyricsOrigin::Embedded)] {
        dispatch(&kit, &engine, Intent::Lyrics(LyricsIntent::Select { key })).await;
        until(&kit, || {
            lyrics(&engine).doc.as_ref().is_some_and(|doc| doc.origin == origin)
        })
        .await;
    }
}

#[tokio::test]
async fn search_and_own_text() {
    let first_hit = search_hit("search made up alpha");
    let second_hit = search_hit("search made up beta");
    let kit = Kit::with_search(json!([first_hit.clone()]), json!([first_hit, second_hit])).await;
    let provider = TestProvider::new(kit.source, SourceKind::Subsonic, kit.rt.clone());
    provider.reply("song", Reply::ok(0, word_lyrics("server")));
    let song = kit.seed(kit.source, "song", "First Song", 180_000, 1);
    let engine = kit.engine(std::slice::from_ref(&provider));

    play(&kit, &engine, Some(song.clone())).await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    assert!(
        lyrics(&engine)
            .choices
            .iter()
            .any(|choice| matches!(choice.origin, LyricsOrigin::Server { .. }))
    );

    dispatch(
        &kit,
        &engine,
        Intent::Lyrics(LyricsIntent::Search {
            artist: "Test Artist".into(),
            title: "First Song".into(),
        }),
    )
    .await;
    until(&kit, || {
        lyrics(&engine)
            .choices
            .iter()
            .filter(|choice| choice.origin == LyricsOrigin::Lrclib)
            .count()
            == 1
    })
    .await;
    let first_key = lyrics(&engine)
        .choices
        .iter()
        .find(|choice| choice.origin == LyricsOrigin::Lrclib)
        .expect("first search choice")
        .key
        .clone();
    assert_eq!(
        lyrics(&engine)
            .choices
            .iter()
            .find(|choice| choice.key == first_key)
            .and_then(|choice| choice.found_as.as_deref()),
        Some("Test Artist - Invented Title")
    );

    // More results arrive between the search and the choice.
    dispatch(
        &kit,
        &engine,
        Intent::Lyrics(LyricsIntent::Search {
            artist: "Test Artist".into(),
            title: "First Song".into(),
        }),
    )
    .await;
    until(&kit, || {
        lyrics(&engine)
            .choices
            .iter()
            .filter(|choice| choice.origin == LyricsOrigin::Lrclib)
            .count()
            >= 2
    })
    .await;

    dispatch(
        &kit,
        &engine,
        Intent::Lyrics(LyricsIntent::Select { key: first_key.clone() }),
    )
    .await;
    until(&kit, || {
        lyrics(&engine)
            .doc
            .as_ref()
            .is_some_and(|doc| doc.origin == LyricsOrigin::Lrclib)
    })
    .await;
    let slice = lyrics(&engine);
    assert_eq!(
        slice.choices.first().map(|choice| choice.key.as_str()),
        Some(first_key.as_str())
    );
    assert_eq!(
        slice.doc.expect("selected lyrics").lines[0].text,
        "search made up alpha"
    );

    let pasted = "pasted made up line one\npasted made up line two";
    dispatch(
        &kit,
        &engine,
        Intent::Lyrics(LyricsIntent::SetText { body: pasted.into() }),
    )
    .await;
    until(&kit, || {
        lyrics(&engine)
            .doc
            .as_ref()
            .is_some_and(|doc| doc.origin == LyricsOrigin::User)
    })
    .await;
    let own = lyrics(&engine).doc.expect("own lyrics");
    assert_eq!(own.lines[1].text, "pasted made up line two");

    let restarted = kit.restart(engine, provider).await;
    play(&kit, &restarted, Some(song)).await;
    until(&kit, || lyrics(&restarted).state == LyricsState::Ready).await;
    let again = lyrics(&restarted).doc.expect("own lyrics after restart");
    assert_eq!(again.origin, LyricsOrigin::User);
    assert_eq!(again.lines[1].text, "pasted made up line two");
}

#[cfg(not(target_family = "wasm"))]
#[tokio::test]
async fn local_tags_and_sidecar_are_told_apart() {
    let kit = Kit::new().await;
    let folder = tempfile::tempdir().unwrap();
    let audio_path = folder.path().join("song.flac");
    std::fs::write(&audio_path, b"").unwrap();
    std::fs::write(
        folder.path().join("song.lrc"),
        "[00:01.00]<00:01.00>sidecar <00:01.50>made up <00:02.00>line",
    )
    .unwrap();
    let sidecars = au_meta::sidecar::find_sidecars(&audio_path);
    assert_eq!(sidecars.len(), 1);
    let provider = TestProvider::new(kit.source, SourceKind::Local, kit.rt.clone());
    let mut both = plain_lyrics("tag made up line");
    both.extend(sidecars);
    provider.reply("root/song.flac", Reply::ok(0, both));
    let audio_text = audio_path.to_string_lossy().into_owned();
    provider.path("root/song.flac", &audio_text);
    let song = kit.seed(kit.source, "root/song.flac", "Local Song", 200_000, 1);
    let engine = kit.engine(std::slice::from_ref(&provider));

    play(&kit, &engine, Some(song)).await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    let slice = lyrics(&engine);
    let chosen = slice.doc.expect("local lyrics");
    assert_eq!(chosen.origin, LyricsOrigin::Sidecar);
    assert_eq!(chosen.sync, SyncLevel::Word);
    assert_eq!(chosen.lines[0].text, "sidecar made up line");
    assert!(
        slice
            .choices
            .iter()
            .any(|choice| choice.origin == LyricsOrigin::Embedded)
    );
    assert!(
        slice
            .choices
            .iter()
            .any(|choice| choice.origin == LyricsOrigin::Sidecar)
    );
    assert_eq!(provider.calls_for("root/song.flac"), 1);
}

#[tokio::test]
async fn online_follows_settings_and_privacy() {
    let kit = Kit::new().await;
    let provider = TestProvider::new(kit.source, SourceKind::Subsonic, kit.rt.clone());
    provider.reply("one", Reply::ok(0, word_lyrics("online")));
    provider.reply("two", Reply::ok(0, word_lyrics("two")));
    let one = kit.seed(kit.source, "one", "First Song", 200_000, 1);
    let two = kit.seed(kit.source, "two", "Second Song", 200_000, 2);
    kit.rt
        .block_on(SettingsRepo::new(kit.db.clone()).set(SettingKey::PrivacyOfflineOnly, json!(true)))
        .unwrap();
    let engine = kit.engine(std::slice::from_ref(&provider));

    play(&kit, &engine, Some(one)).await;
    until(&kit, || lyrics(&engine).state != LyricsState::Loading).await;
    assert_eq!(provider.calls_for("one"), 0, "offline only blocks the server");
    assert_eq!(lyrics(&engine).state, LyricsState::None);

    dispatch(
        &kit,
        &engine,
        Intent::Settings(SettingsIntent::Set {
            key: SettingKey::PrivacyOfflineOnly,
            value: json!(false),
        }),
    )
    .await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    assert_eq!(provider.calls_for("one"), 1);
    assert_eq!(
        lyrics(&engine).doc.expect("online lyrics").lines[0].text,
        "made up online"
    );

    dispatch(
        &kit,
        &engine,
        Intent::Settings(SettingsIntent::Set {
            key: SettingKey::LyricsOnline,
            value: json!(false),
        }),
    )
    .await;
    play(&kit, &engine, Some(two)).await;
    until(&kit, || lyrics(&engine).state != LyricsState::Loading).await;
    assert_eq!(provider.calls_for("two"), 0, "lyrics.online off means no server");
    assert_eq!(lyrics(&engine).state, LyricsState::None);

    dispatch(
        &kit,
        &engine,
        Intent::Settings(SettingsIntent::Set {
            key: SettingKey::LyricsOnline,
            value: json!(true),
        }),
    )
    .await;
    until(&kit, || lyrics(&engine).state == LyricsState::Ready).await;
    assert_eq!(provider.calls_for("two"), 1);
    assert_eq!(lyrics(&engine).doc.expect("lyrics again").lines[0].text, "made up two");
}

//! Finding the best lyrics from embedded tags, sidecar files, servers and lrclib.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]
#![cfg(feature = "finder")]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, UnixMs};
use au_contracts::library::{KeyedAlbum, KeyedName, KeyedTrack};
use au_contracts::lyrics::{LyricsFormat, LyricsLayer, LyricsOrigin, LyricsState, RawLyrics, SyncLevel};
use au_contracts::model::{AudioFormat, Codec, ReplayGain, Track};
use au_contracts::provider::{RemoteTrack, SourceConfig, SourceKind};
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_lyrics::lrclib::client_name;
use au_lyrics::pipeline::{FindCtx, Finder, Places, ServerLyrics};
use au_net::http::{Net, NetConfig};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::media::{MediaRepo, StoredLyrics};
use au_store::sources::SourceRepo;
use au_testkit::{FixtureServer, Route, START};

const TTL_14_DAYS: u64 = 14 * 24 * 60 * 60 * 1000;

struct TestRuntime {
    mono: AtomicU64,
}

impl TestRuntime {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            mono: AtomicU64::new(0),
        })
    }

    fn advance_ms(&self, ms: u64) {
        self.mono.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Runtime for TestRuntime {
    fn spawn(&self, _name: &'static str, task: BoxFut<'static, ()>) -> TaskHandle {
        let handle = tokio::spawn(task).abort_handle();
        TaskHandle::new(move || handle.abort())
    }

    fn sleep_ms(&self, _ms: u64) -> BoxFut<'static, ()> {
        // The fixture server answers at once; a timeout that never fires is enough.
        Box::pin(std::future::pending::<()>())
    }

    fn unix_ms(&self) -> UnixMs {
        START.saturating_add(i64::try_from(self.mono_ms()).unwrap_or(i64::MAX))
    }

    fn mono_ms(&self) -> u64 {
        self.mono.load(Ordering::SeqCst)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
enum ServerReply {
    Lyrics(Vec<ServerLyrics>),
    Fail(CoreError),
}

struct FakePlaces {
    embedded: Mutex<Vec<RawLyrics>>,
    sidecar: Mutex<Vec<RawLyrics>>,
    server: Mutex<ServerReply>,
    calls: Mutex<Vec<&'static str>>,
}

impl FakePlaces {
    fn new() -> Self {
        Self {
            embedded: Mutex::new(Vec::new()),
            sidecar: Mutex::new(Vec::new()),
            server: Mutex::new(ServerReply::Lyrics(Vec::new())),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn set_embedded(&self, raw: Vec<RawLyrics>) {
        *lock(&self.embedded) = raw;
    }

    fn set_sidecar(&self, raw: Vec<RawLyrics>) {
        *lock(&self.sidecar) = raw;
    }

    fn set_server(&self, reply: ServerReply) {
        *lock(&self.server) = reply;
    }

    fn calls(&self) -> Vec<&'static str> {
        lock(&self.calls).clone()
    }

    fn server_calls(&self) -> usize {
        self.calls().into_iter().filter(|name| *name == "server").count()
    }
}

impl Places for FakePlaces {
    fn embedded(&self, _track: &Track) -> BoxFut<'_, Result<Vec<RawLyrics>, CoreError>> {
        lock(&self.calls).push("embedded");
        let raw = lock(&self.embedded).clone();
        Box::pin(std::future::ready(Ok(raw)))
    }

    fn sidecar(&self, _track: &Track) -> BoxFut<'_, Result<Vec<RawLyrics>, CoreError>> {
        lock(&self.calls).push("sidecar");
        let raw = lock(&self.sidecar).clone();
        Box::pin(std::future::ready(Ok(raw)))
    }

    fn server(&self, _track: &Track) -> BoxFut<'_, Result<Vec<ServerLyrics>, CoreError>> {
        lock(&self.calls).push("server");
        let reply = lock(&self.server).clone();
        Box::pin(std::future::ready(match reply {
            ServerReply::Lyrics(lyrics) => Ok(lyrics),
            ServerReply::Fail(error) => Err(error),
        }))
    }
}

struct Kit {
    rt: Arc<TestRuntime>,
    db: Db,
    source: SourceId,
    net: Arc<Net>,
}

impl Kit {
    async fn new() -> Self {
        let rt = TestRuntime::new();
        let db = Db::open(
            DbConfig {
                location: DbLocation::Memory,
                readers: 1,
            },
            rt.clone(),
        )
        .await
        .expect("db");
        let source = SourceRepo::new(db.clone())
            .add(
                SourceConfig {
                    id: SourceId(0),
                    kind: SourceKind::Local,
                    name: "Test source".to_owned(),
                    enabled: true,
                    priority: 0,
                    base_url: None,
                    username: None,
                    options: serde_json::json!({}),
                },
                START,
            )
            .await
            .expect("source");
        let net = Net::new(NetConfig::new(), rt.clone());
        Self { rt, db, source, net }
    }

    fn finder(&self, server: &FixtureServer) -> Finder {
        Finder::new(self.db.clone(), self.net.clone(), self.rt.clone()).with_base_url(server.url())
    }

    async fn track(&self, title: &str, artist: &str, duration_ms: u32) -> Track {
        let key = format!("{}|{}", title.to_lowercase(), artist.to_lowercase());
        let remote = RemoteTrack {
            item: key.clone(),
            title: title.to_owned(),
            artists: vec![artist.to_owned()],
            album: Some("Test Album".to_owned()),
            album_artist: Some(artist.to_owned()),
            disc_no: Some(1),
            track_no: Some(1),
            year: Some(2024),
            genres: Vec::new(),
            duration_ms,
            format: AudioFormat {
                codec: Codec::Flac,
                sample_rate_hz: Some(44_100),
                bit_depth: Some(16),
                channels: Some(2),
                bitrate_kbps: None,
            },
            size_bytes: None,
            path: None,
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
        };
        let artist_key = artist.to_lowercase();
        let keyed = KeyedTrack {
            remote,
            key: key.clone(),
            sort_title: title.to_lowercase(),
            artists: vec![KeyedName {
                name: artist.to_owned(),
                key: artist_key.clone(),
            }],
            album: Some(KeyedAlbum {
                title: "Test Album".to_owned(),
                key: "test album".to_owned(),
                artist: Some(KeyedName {
                    name: artist.to_owned(),
                    key: artist_key,
                }),
                compilation: false,
            }),
            reading: String::new(),
        };
        LibraryRepo::new(self.db.clone())
            .upsert(self.source, vec![keyed])
            .await
            .expect("upsert");
        LibraryRepo::new(self.db.clone())
            .find_by_match_key(&key)
            .await
            .expect("track lookup")
            .expect("track")
    }
}

fn json_route(path: &str, value: &serde_json::Value) -> Route {
    Route::new(path, serde_json::to_vec(value).expect("json")).kind("application/json")
}

fn not_found_get() -> Route {
    Route::new("/api/get", Vec::new()).status(404)
}

fn empty_search() -> Route {
    json_route("/api/search", &serde_json::json!([]))
}

fn raw_plain(body: &str) -> RawLyrics {
    RawLyrics {
        format: LyricsFormat::Plain,
        lang: None,
        body: body.to_owned(),
        layer: LyricsLayer::Main,
    }
}

fn raw_lrc(body: &str) -> RawLyrics {
    RawLyrics {
        format: LyricsFormat::Lrc,
        lang: None,
        body: body.to_owned(),
        layer: LyricsLayer::Main,
    }
}

fn raw_enhanced(body: &str) -> RawLyrics {
    RawLyrics {
        format: LyricsFormat::EnhancedLrc,
        lang: None,
        body: body.to_owned(),
        layer: LyricsLayer::Main,
    }
}

fn server_line(track: &Track, body: &str) -> ServerReply {
    let source = track.versions.first().expect("version").source;
    ServerReply::Lyrics(vec![ServerLyrics {
        source,
        raw: vec![raw_lrc(body)],
    }])
}

fn server_words(track: &Track) -> ServerReply {
    let source = track.versions.first().expect("version").source;
    ServerReply::Lyrics(vec![ServerLyrics {
        source,
        raw: vec![raw_enhanced("[00:01.00]<00:01.00>server <00:01.50>words")],
    }])
}

fn word_lrclib() -> serde_json::Value {
    let yaml = concat!(
        "version: '1.0'\n",
        "metadata:\n",
        "  language: 'en'\n",
        "lines:\n",
        "  - text: 'word one'\n",
        "    start_ms: 1000\n",
        "    end_ms: 2000\n",
        "    words:\n",
        "      - text: 'word '\n",
        "        start_ms: 1000\n",
        "        end_ms: 1500\n",
        "      - text: 'one'\n",
        "        start_ms: 1500\n",
        "        end_ms: 2000\n",
        "  - text: 'word two'\n",
        "    start_ms: 3000\n",
        "    end_ms: 4000\n",
    );
    serde_json::json!({
        "trackName": "Made Up Title",
        "artistName": "Test Artist",
        "duration": 180,
        "instrumental": false,
        "hasWordSync": true,
        "lyricsfile": yaml,
    })
}

async fn stored(kit: &Kit, track: &Track) -> Vec<StoredLyrics> {
    MediaRepo::new(kit.db.clone())
        .lyrics(track.id)
        .await
        .expect("stored lyrics")
}

#[tokio::test]
async fn local_lyrics_skip_network_until_search_or_online_preference() {
    let kit = Kit::new().await;
    let track = kit.track("Made Up Title", "Test Artist", 180_000).await;
    let places = FakePlaces::new();
    places.set_embedded(vec![raw_enhanced("[00:01.00]<00:01.00>local <00:01.50>words")]);
    let server = FixtureServer::start(vec![json_route("/api/get", &word_lrclib())]).await;
    let finder = kit.finder(&server);
    let ctx = FindCtx {
        places: &places,
        background: false,
    };
    finder.set_prefer_online(false);
    let first = finder.find(&track, &ctx).await;
    assert_eq!(first.chosen.unwrap().origin, LyricsOrigin::Embedded);
    let local = first.choices[0].key.clone();
    assert_eq!(places.server_calls(), 0);
    assert!(server.requests().is_empty());

    finder.set_prefer_online(true);
    let mut preview = None;
    let second = finder
        .find_with_preview(&track, &ctx, |doc| preview = Some(doc.origin.clone()))
        .await;
    assert_eq!(preview, Some(LyricsOrigin::Embedded));
    assert_eq!(second.chosen.unwrap().origin, LyricsOrigin::Lrclib);
    assert_eq!(server.requests().len(), 1);
    let online = second.choices[0].key.clone();
    finder.choose(&track, &local).await.unwrap();
    assert_eq!(
        finder.find(&track, &ctx).await.chosen.unwrap().origin,
        LyricsOrigin::Embedded
    );
    finder.clear_selection(track.id);
    assert_eq!(
        finder.find(&track, &ctx).await.chosen.unwrap().origin,
        LyricsOrigin::Lrclib
    );
    finder.set_prefer_online(false);
    assert_eq!(
        finder.find(&track, &ctx).await.chosen.unwrap().origin,
        LyricsOrigin::Embedded
    );
    finder.choose(&track, &online).await.unwrap();
    assert_eq!(
        finder.find(&track, &ctx).await.chosen.unwrap().origin,
        LyricsOrigin::Lrclib
    );
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn better_sync_wins() {
    let kit = Kit::new().await;
    let track = kit.track("Made Up Title", "Test Artist", 180_000).await;
    let places = FakePlaces::new();
    places.set_embedded(vec![raw_plain("embedded line one\nembedded line two")]);

    let fail = FixtureServer::start(vec![Route::new("/api/get", Vec::new()).status(500)]).await;
    let finder = kit.finder(&fail);
    finder.set_online(false);
    let first = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    assert_eq!(first.state, LyricsState::Ready);
    let chosen = first.chosen.expect("embedded chosen");
    assert_eq!(chosen.origin, LyricsOrigin::Embedded);
    assert_eq!(chosen.sync, SyncLevel::None);
    assert_eq!(chosen.lines[0].text, "embedded line one");
    assert!(fail.requests().is_empty());

    finder.set_online(true);
    places.set_server(server_line(
        &track,
        "[00:01.00]server line one\n[00:03.00]server line two",
    ));
    let second = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    let chosen = second.chosen.expect("server chosen");
    assert_eq!(chosen.origin, LyricsOrigin::Server { source: kit.source });
    assert_eq!(chosen.sync, SyncLevel::Line);
    assert_eq!(chosen.lines[1].text, "server line two");
    assert_eq!(fail.requests().len(), 1);

    let rows = stored(&kit, &track).await;
    let server_row = rows
        .iter()
        .find(|row| matches!(&row.origin, LyricsOrigin::Server { .. }))
        .expect("server row");
    assert_eq!(server_row.lines[0].start_ms, Some(1_000));
    assert_eq!(server_row.lines[0].text, "server line one");

    let word = FixtureServer::start(vec![json_route("/api/get", &word_lrclib())]).await;
    let finder = kit.finder(&word);
    let third = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    let chosen = third.chosen.expect("lrclib chosen");
    assert_eq!(chosen.origin, LyricsOrigin::Lrclib);
    assert_eq!(chosen.sync, SyncLevel::Word);
    assert_eq!(chosen.lines[0].text, "word one");
    assert!(!chosen.lines[0].words.is_empty());
    assert_eq!(word.requests().len(), 1);
    let agent = client_name();
    assert_eq!(word.requests()[0].header("user-agent"), Some(agent.as_str()));

    let rows = stored(&kit, &track).await;
    let lrclib_row = rows
        .iter()
        .find(|row| row.origin == LyricsOrigin::Lrclib)
        .expect("lrclib row");
    assert_eq!(lrclib_row.lines[0].start_ms, Some(1_000));
    assert_eq!(lrclib_row.lines[0].text, "word one");

    let calls = places.calls();
    assert!(calls.contains(&"embedded"));
    assert!(calls.contains(&"sidecar"));
    assert!(calls.contains(&"server"));
}

#[tokio::test]
async fn server_word_sync_skips_lrclib() {
    let kit = Kit::new().await;
    let track = kit.track("Made Up Title", "Test Artist", 180_000).await;
    let places = FakePlaces::new();
    places.set_server(server_words(&track));
    let server = FixtureServer::start(vec![json_route("/api/get", &word_lrclib()), empty_search()]).await;
    let finder = kit.finder(&server);
    let result = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    let chosen = result.chosen.expect("server word chosen");
    assert_eq!(chosen.origin, LyricsOrigin::Server { source: kit.source });
    assert_eq!(chosen.sync, SyncLevel::Word);
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn choice_is_by_key() {
    let kit = Kit::new().await;
    let track = kit.track("Made Up Title", "Test Artist", 180_000).await;
    let places = FakePlaces::new();
    places.set_embedded(vec![raw_plain("embedded words")]);
    places.set_server(server_line(&track, "[00:02.00]server line"));
    let search = serde_json::json!([
        {
            "trackName": "Made Up Title",
            "artistName": "Test Artist",
            "duration": 180,
            "plainLyrics": "search hit one"
        },
        {
            "trackName": "Made Up Title",
            "artistName": "Test Artist",
            "duration": 180,
            "plainLyrics": "search hit two"
        }
    ]);
    let server = FixtureServer::start(vec![not_found_get(), json_route("/api/search", &search)]).await;
    let finder = kit.finder(&server);
    let first = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    let embedded_key = first
        .choices
        .iter()
        .find(|choice| choice.origin == LyricsOrigin::Embedded)
        .expect("embedded choice")
        .key
        .clone();

    let found = finder.search(&track, "Test Artist", "Made Up Title").await;
    assert_eq!(found.len(), 2);
    assert!(
        found
            .iter()
            .all(|choice| choice.found_as.as_deref() == Some("Test Artist - Made Up Title"))
    );
    let hit_two_key = found[1].key.clone();

    let second = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    assert!(second.choices.len() >= 4);
    assert!(second.choices.iter().any(|choice| choice.key == embedded_key));
    assert!(second.choices.iter().any(|choice| choice.key == hit_two_key));

    finder.choose(&track, &embedded_key).await.expect("choose embedded");
    let third = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    assert_eq!(third.choices[0].key, embedded_key);
    let chosen = third.chosen.expect("embedded chosen");
    assert_eq!(chosen.origin, LyricsOrigin::Embedded);
    assert_eq!(chosen.lines[0].text, "embedded words");

    finder.choose(&track, &hit_two_key).await.expect("choose hit two");
    let fourth = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    assert_eq!(fourth.choices[0].key, hit_two_key);
    let chosen = fourth.chosen.expect("hit two chosen");
    assert_eq!(chosen.origin, LyricsOrigin::Lrclib);
    assert_eq!(chosen.lines[0].text, "search hit two");
}

#[tokio::test]
async fn user_choice_is_kept() {
    let kit = Kit::new().await;
    let track = kit.track("Made Up Title", "Test Artist", 180_000).await;
    let places = FakePlaces::new();
    places.set_embedded(vec![raw_plain("embedded words")]);
    places.set_server(server_line(&track, "[00:01.00]server line"));
    let word = FixtureServer::start(vec![json_route("/api/get", &word_lrclib())]).await;
    let finder = kit.finder(&word);
    let first = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    assert_eq!(first.chosen.expect("word").origin, LyricsOrigin::Lrclib);
    let server_key = first
        .choices
        .iter()
        .find(|choice| matches!(&choice.origin, LyricsOrigin::Server { .. }))
        .expect("server choice")
        .key
        .clone();

    finder.choose(&track, &server_key).await.expect("choose server");
    let second = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    let chosen = second.chosen.expect("server chosen");
    assert_eq!(chosen.origin, LyricsOrigin::Server { source: kit.source });
    assert_eq!(chosen.sync, SyncLevel::Line);

    let fresh = kit.finder(&word);
    let third = fresh
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    let chosen = third.chosen.expect("remembered choice");
    assert_eq!(chosen.origin, LyricsOrigin::Server { source: kit.source });
}

#[tokio::test]
async fn own_text_wins() {
    let kit = Kit::new().await;
    let track = kit.track("Made Up Title", "Test Artist", 180_000).await;
    let places = FakePlaces::new();
    places.set_embedded(vec![raw_plain("embedded words")]);
    let word = FixtureServer::start(vec![json_route("/api/get", &word_lrclib())]).await;
    let finder = kit.finder(&word);
    let first = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    assert_eq!(first.chosen.expect("word").sync, SyncLevel::Word);

    let lrc = "[00:05.00]my own first line\n[00:08.00]my own second line";
    finder.set_text(&track, Some(lrc)).await.expect("set lrc");
    let second = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    let chosen = second.chosen.expect("own lrc");
    assert_eq!(chosen.origin, LyricsOrigin::User);
    assert_eq!(chosen.sync, SyncLevel::Line);
    assert_eq!(chosen.lines[0].text, "my own first line");
    let rows = stored(&kit, &track).await;
    let user_row = rows
        .iter()
        .find(|row| row.origin == LyricsOrigin::User)
        .expect("user row");
    assert_eq!(user_row.lines[0].start_ms, Some(5_000));
    assert_eq!(user_row.lines[1].start_ms, Some(8_000));

    let plain = "plain own line\nother own line";
    finder.set_text(&track, Some(plain)).await.expect("set plain");
    let third = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    let chosen = third.chosen.expect("own plain");
    assert_eq!(chosen.origin, LyricsOrigin::User);
    assert_eq!(chosen.sync, SyncLevel::None);
    assert_eq!(chosen.lines[1].text, "other own line");
    let rows = stored(&kit, &track).await;
    let user_row = rows
        .iter()
        .find(|row| row.origin == LyricsOrigin::User)
        .expect("user row");
    assert!(user_row.lines.iter().all(|line| line.start_ms.is_none()));
    assert_eq!(user_row.lines[0].text, "plain own line");

    for empty in ["[ar:Studio Ensemble]", "[00:01.00]\n[00:02.00]"] {
        let error = finder.set_text(&track, Some(empty)).await.expect_err("no words");
        assert_eq!(error.code, ErrorCode::InvalidInput);
        let preserved = stored(&kit, &track)
            .await
            .into_iter()
            .find(|row| row.origin == LyricsOrigin::User)
            .expect("invalid replacements leave the saved lyrics intact");
        assert!(preserved.chosen);
        assert_eq!(preserved.lines[0].text, "plain own line");
    }

    finder.set_text(&track, None).await.expect("remove own");
    let fourth = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    let chosen = fourth.chosen.expect("word again");
    assert_eq!(chosen.origin, LyricsOrigin::Lrclib);
    assert_eq!(chosen.sync, SyncLevel::Word);
}

#[tokio::test]
async fn lrclib_match_rules() {
    let kit = Kit::new().await;
    let track = kit.track("Made Up Title", "Test Artist", 180_000).await;
    let places = FakePlaces::new();
    let search = serde_json::json!([
        {
            "trackName": "Made Up Title",
            "artistName": "Another Artist",
            "duration": 180,
            "plainLyrics": "wrong artist invented line"
        },
        {
            "trackName": "Made Up Title",
            "artistName": "Test Artist",
            "duration": 183,
            "plainLyrics": "too long invented line"
        },
        {
            "trackName": "made up title",
            "artistName": "TEST ARTIST",
            "duration": 182,
            "plainLyrics": "kept invented line"
        }
    ]);
    let server = FixtureServer::start(vec![not_found_get(), json_route("/api/search", &search)]).await;
    let finder = kit.finder(&server);
    let result = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    let chosen = result.chosen.expect("matched hit");
    assert_eq!(chosen.origin, LyricsOrigin::Lrclib);
    assert_eq!(chosen.lines[0].text, "kept invented line");
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].target.starts_with("/api/get?"));
    assert!(requests[1].target.starts_with("/api/search?"));
    assert!(requests[0].target.contains("duration=180"));
    let agent = client_name();
    assert!(
        requests
            .iter()
            .all(|request| request.header("user-agent") == Some(agent.as_str()))
    );
    assert!(!agent.contains('@'));
}

#[tokio::test]
async fn online_off_means_no_request() {
    let kit = Kit::new().await;
    let track = kit.track("Made Up Title", "Test Artist", 180_000).await;
    let places = FakePlaces::new();
    places.set_embedded(vec![raw_plain("embedded words")]);
    places.set_server(server_line(&track, "[00:01.00]server words"));
    let server = FixtureServer::start(vec![not_found_get(), empty_search()]).await;
    let finder = kit.finder(&server);
    finder.set_online(false);
    let result = finder
        .find(
            &track,
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    let chosen = result.chosen.expect("embedded");
    assert_eq!(chosen.origin, LyricsOrigin::Embedded);
    assert!(server.requests().is_empty());
    assert_eq!(places.server_calls(), 0);
    assert!(!places.calls().contains(&"server"));
    let choices = finder.search(&track, "Test Artist", "Made Up Title").await;
    assert!(choices.is_empty());
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn not_found_is_cached() {
    let kit = Kit::new().await;
    let track = kit.track("Made Up Title", "Test Artist", 180_000).await;
    let places = FakePlaces::new();
    let server = FixtureServer::start(vec![not_found_get(), empty_search()]).await;
    let finder = kit.finder(&server);
    let ctx = FindCtx {
        places: &places,
        background: false,
    };
    let first = finder.find(&track, &ctx).await;
    assert_eq!(first.state, LyricsState::NotFound);
    assert!(first.chosen.is_none());
    assert_eq!(server.requests().len(), 2);
    assert_eq!(places.server_calls(), 1);

    let second = finder.find(&track, &ctx).await;
    assert_eq!(second.state, LyricsState::NotFound);
    assert_eq!(server.requests().len(), 2);
    assert_eq!(places.server_calls(), 1);

    kit.rt.advance_ms(TTL_14_DAYS + 1);
    let third = finder.find(&track, &ctx).await;
    assert_eq!(third.state, LyricsState::NotFound);
    assert_eq!(server.requests().len(), 4);
    assert_eq!(places.server_calls(), 2);
}

#[tokio::test]
async fn instrumental_is_known() {
    let kit = Kit::new().await;
    let track = kit.track("Made Up Title", "Test Artist", 180_000).await;
    let places = FakePlaces::new();
    let get = serde_json::json!({
        "trackName": "Made Up Title",
        "artistName": "Test Artist",
        "duration": 180,
        "instrumental": true,
        "plainLyrics": serde_json::Value::Null,
        "syncedLyrics": serde_json::Value::Null,
    });
    let server = FixtureServer::start(vec![json_route("/api/get", &get)]).await;
    let finder = kit.finder(&server);
    let ctx = FindCtx {
        places: &places,
        background: false,
    };
    let first = finder.find(&track, &ctx).await;
    assert_eq!(first.state, LyricsState::Instrumental);
    assert!(first.chosen.is_none());
    assert!(first.choices.is_empty());
    assert_eq!(server.requests().len(), 1);

    let second = finder.find(&track, &ctx).await;
    assert_eq!(second.state, LyricsState::Instrumental);
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn server_down_uses_the_rest() {
    let kit = Kit::new().await;
    let track = kit.track("Made Up Title", "Test Artist", 180_000).await;
    let places = FakePlaces::new();
    places.set_embedded(vec![raw_plain("embedded words")]);
    places.set_sidecar(vec![raw_lrc("[00:02.00]sidecar line one\n[00:04.00]sidecar line two")]);
    places.set_server(ServerReply::Fail(CoreError::new(ErrorCode::Offline, "server is down")));
    let server = FixtureServer::start(vec![not_found_get(), empty_search()]).await;
    let finder = kit.finder(&server);
    let ctx = FindCtx {
        places: &places,
        background: false,
    };
    let first = finder.find(&track, &ctx).await;
    assert_eq!(first.state, LyricsState::Ready);
    let chosen = first.chosen.expect("sidecar chosen");
    assert_eq!(chosen.origin, LyricsOrigin::Sidecar);
    assert_eq!(chosen.sync, SyncLevel::Line);
    assert_eq!(chosen.lines[0].text, "sidecar line one");
    assert_eq!(places.server_calls(), 1);
    assert_eq!(server.requests().len(), 2);

    places.set_server(server_words(&track));
    let second = finder.find(&track, &ctx).await;
    let chosen = second.chosen.expect("server chosen");
    assert_eq!(chosen.origin, LyricsOrigin::Server { source: kit.source });
    assert_eq!(chosen.sync, SyncLevel::Word);
    assert_eq!(places.server_calls(), 2);
    assert_eq!(server.requests().len(), 2);
}

#[tokio::test]
async fn background_requests_are_limited() {
    let kit = Kit::new().await;
    let places = FakePlaces::new();
    let server = FixtureServer::start(vec![not_found_get(), empty_search()]).await;
    let finder = kit.finder(&server);
    let mut tracks = Vec::new();
    for index in 0..6 {
        tracks.push(kit.track(&format!("Song {index}"), "Test Artist", 180_000).await);
    }
    for track in &tracks {
        finder
            .find(
                track,
                &FindCtx {
                    places: &places,
                    background: true,
                },
            )
            .await;
    }
    assert_eq!(server.requests().len(), 5);

    // A search the user started is not held back.
    let found = finder.search(&tracks[0], "Test Artist", "Made Up Title").await;
    assert!(found.is_empty());
    assert_eq!(server.requests().len(), 7); // Artist and title, then title alone.

    // Neither is the song that is playing.
    let foreground = finder
        .find(
            &tracks[3],
            &FindCtx {
                places: &places,
                background: false,
            },
        )
        .await;
    assert_eq!(foreground.state, LyricsState::NotFound);
    assert_eq!(server.requests().len(), 9);

    // A song whose lookup already reached lrclib is not asked again in the background.
    kit.rt.advance_ms(60_000);
    let claimed = finder
        .find(
            &tracks[2],
            &FindCtx {
                places: &places,
                background: true,
            },
        )
        .await;
    assert_eq!(claimed.state, LyricsState::None);
    assert_eq!(server.requests().len(), 9);

    let after_window = finder
        .find(
            &tracks[5],
            &FindCtx {
                places: &places,
                background: true,
            },
        )
        .await;
    assert_eq!(after_window.state, LyricsState::NotFound);
    assert_eq!(server.requests().len(), 11);
}

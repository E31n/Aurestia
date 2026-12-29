//! Source management through the public engine and a real library.
#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::task::{Context, Waker};

use au_contracts::engine::{
    EngineApi, Intent, LibraryIntent, NoticeLevel, PlayStatus, PlayTarget, Query, QueryResult, QueueIntent,
    SourceIntent, SourceState, SourceStatus, Start, SystemWarning, TrackFilter, TrackSort,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs};
use au_contracts::platform::{Battery, Dirs, Network, Platform, Secret, SecretStore};
use au_contracts::provider::{Capabilities, MediaProvider, Providers, SourceConfig, SourceKind};
use au_contracts::rt::{BoxFut, Runtime};
use au_engine::spine::Part;
use au_engine::{Engine, EngineBuilder, ProviderFactories, ProviderFactory};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::sources::SourceRepo;
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeProvider, FakeRuntime, library};
use serde_json::json;
use tokio::sync::watch;

fn config(name: &str) -> SourceConfig {
    SourceConfig {
        id: SourceId(0),
        kind: SourceKind::Subsonic,
        name: name.into(),
        enabled: true,
        priority: 0,
        base_url: Some("music.example.com/".into()),
        username: Some("listener".into()),
        options: json!({}),
    }
}

struct Factory {
    rt: Arc<FakeRuntime>,
    made: Mutex<BTreeMap<SourceId, Arc<FakeProvider>>>,
}

impl ProviderFactory for Factory {
    fn build(&self, cfg: SourceConfig, secret: Option<Secret>) -> Result<Arc<dyn MediaProvider>, CoreError> {
        if secret.is_none() {
            return Err(CoreError::new(ErrorCode::Unauthorized, "missing credential"));
        }
        let mut songs = library(17, 2);
        for song in &mut songs {
            song.title = format!("{} {}", cfg.name, song.item);
        }
        let mut provider = FakeProvider::with(songs).id(cfg.id);
        if cfg.name.contains("live") {
            provider = provider.capabilities(Capabilities::LIVE_SEARCH);
        }
        if cfg.name.contains("slow") {
            provider = provider.latency(self.rt.clone(), 10_000);
        }
        if cfg.name == "pinned" && cfg.options["certificateSha256"] != "aabbcc" {
            provider.fail_next(CoreError::new(
                ErrorCode::Certificate {
                    sha256: "aabbcc".into(),
                },
                "certificate unknown",
            ));
        }
        let provider = Arc::new(provider);
        self.made.lock().unwrap().insert(cfg.id, provider.clone());
        Ok(provider)
    }
}

struct App {
    rt: Arc<FakeRuntime>,
    db: Db,
    platform: Arc<dyn Platform>,
    audio: Arc<FakeAudio>,
    factory: Arc<Factory>,
    engine: Engine,
}

impl App {
    fn new() -> Self {
        Self::with(FakePlatform::new())
    }

    fn with(platform: Arc<dyn Platform>) -> Self {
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
        let factory = Arc::new(Factory {
            rt: rt.clone(),
            made: Mutex::default(),
        });
        let mut factories = ProviderFactories::new();
        factories.insert(SourceKind::Subsonic, factory.clone());
        let engine = EngineBuilder {
            rt: rt.clone(),
            db: Some(db.clone()),
            files: FakeFiles::new(),
            platform: platform.clone(),
            audio: audio.clone(),
            net: None,
            factories,
            hooks: Default::default(),
        }
        .build();
        rt.block_on(engine.ready());
        rt.run_until_idle();
        Self {
            rt,
            db,
            platform,
            audio,
            factory,
            engine,
        }
    }

    fn send(&self, intent: SourceIntent) {
        self.engine.dispatch(Intent::Source(intent));
        self.rt.run_until_idle();
    }

    fn add(&self, name: &str) -> SourceId {
        let before = self.engine.slices().sources.borrow().sources.len();
        self.send(SourceIntent::Add {
            config: config(name),
            secret: Some(Secret::new("sample")),
        });
        self.engine.slices().sources.borrow().sources[before].config.id
    }

    fn status(&self, id: SourceId) -> SourceStatus {
        self.engine
            .slices()
            .sources
            .borrow()
            .sources
            .iter()
            .find(|s| s.config.id == id)
            .unwrap()
            .clone()
    }

    fn provider(&self, id: SourceId) -> Arc<FakeProvider> {
        self.factory.made.lock().unwrap()[&id].clone()
    }

    fn probe(&self, config: SourceConfig) -> Result<QueryResult, CoreError> {
        self.rt.block_on(self.engine.query(Query::TestSource {
            config,
            secret: Some(Secret::new("sample")),
        }))
    }

    fn secret(&self, id: SourceId) -> Option<Secret> {
        self.rt
            .block_on(self.platform.secrets().get(&format!("source:{}", id.0)))
            .unwrap()
    }

    fn tracks(&self, id: SourceId) -> Vec<TrackId> {
        self.rt
            .block_on(LibraryRepo::new(self.db.clone()).tracks(TrackFilter::Source(id), TrackSort::default(), 0, 20))
            .unwrap()
            .items
            .into_iter()
            .map(|t| t.id)
            .collect()
    }

    fn play(&self, tracks: Vec<TrackId>) {
        self.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(tracks),
            start: Start::First,
            shuffle: None,
        }));
        self.rt.run_until_idle();
        assert_eq!(self.engine.slices().playback.borrow().status, PlayStatus::Playing);
    }

    fn quiet(&self) {
        assert!(
            self.engine
                .next_notice()
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
    }
}

#[test]
fn library_selection_preserves_credentials_and_rejects_invalid_scopes() {
    let app = App::new();
    let id = app.add("Music");
    let mut cfg = app.status(id).config;
    for invalid in [json!([]), json!([""]), json!(["a", "a"]), json!([1]), json!("all")] {
        cfg.options["libraryIds"] = invalid;
        assert_eq!(app.probe(cfg.clone()).unwrap_err().code, ErrorCode::InvalidInput);
    }
    cfg.options["libraryIds"] = json!(["1", "2"]);
    app.send(SourceIntent::Update {
        config: cfg.clone(),
        secret: None,
    });
    assert_eq!(app.status(id).config, cfg);
    assert_eq!(app.secret(id).unwrap().expose(), "sample");
    assert_eq!(
        app.rt
            .block_on(app.engine.query(Query::SourceLibraries { source: id }))
            .unwrap_err()
            .code,
        ErrorCode::Unsupported
    );
    assert_eq!(
        app.rt
            .block_on(app.engine.query(Query::ArtistBio {
                id: au_contracts::ids::ArtistId(9999)
            }))
            .unwrap(),
        QueryResult::ArtistBio(None)
    );
}

#[test]
fn test_does_not_save_anything() {
    let app = App::new();
    assert!(matches!(app.probe(config("probe")), Ok(QueryResult::SourceHealth(_))));
    assert!(
        app.rt
            .block_on(SourceRepo::new(app.db.clone()).list())
            .unwrap()
            .is_empty()
    );
    assert!(app.engine.slices().sources.borrow().sources.is_empty());
    assert!(app.engine.cx(Part::Sources).providers.enabled().is_empty());
    assert!(app.secret(SourceId(0)).is_none());
    assert!(app.secret(SourceId(1)).is_none());
    app.quiet();
}

#[test]
fn untrusted_certificate_can_be_accepted() {
    let app = App::new();
    let mut cfg = config("pinned");
    let ErrorCode::Certificate { sha256 } = app.probe(cfg.clone()).unwrap_err().code else {
        panic!()
    };
    assert_eq!(sha256, "aabbcc");
    cfg.options["certificateSha256"] = json!(sha256);
    app.send(SourceIntent::Add {
        config: cfg,
        secret: Some(Secret::new("sample")),
    });
    let status = app.status(SourceId(1));
    assert_eq!(status.tracks, 2);
    assert!(status.last_sync_at.is_some());
    assert_eq!(status.config.options["certificateSha256"], sha256);
    assert!(!format!("{status:?}").contains("sample"));
    app.quiet();
}

// A keychain that can be read but refuses writes.
struct Locked(Arc<FakePlatform>);

impl SecretStore for Locked {
    fn get<'a>(&'a self, _: &'a str) -> BoxFut<'a, Result<Option<Secret>, CoreError>> {
        Box::pin(async { Ok(None) })
    }
    fn set<'a>(&'a self, _: &'a str, _: &'a Secret) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async { Err(CoreError::new(ErrorCode::PermissionDenied, "locked")) })
    }
    fn delete<'a>(&'a self, _: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async { Err(CoreError::new(ErrorCode::PermissionDenied, "locked")) })
    }
}

impl Platform for Locked {
    fn dirs(&self) -> Dirs {
        self.0.dirs()
    }
    fn device_name(&self) -> String {
        self.0.device_name()
    }
    fn secrets(&self) -> Arc<dyn SecretStore> {
        Arc::new(Self(self.0.clone()))
    }
    fn network(&self) -> watch::Receiver<Network> {
        self.0.network()
    }
    fn battery(&self) -> watch::Receiver<Option<Battery>> {
        self.0.battery()
    }
    fn utc_offset_min(&self, at: UnixMs) -> i32 {
        self.0.utc_offset_min(at)
    }
    fn warnings(&self) -> watch::Receiver<Vec<SystemWarning>> {
        self.0.warnings()
    }
    fn read_chosen<'a>(&'a self, path: &'a str, max: u64) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        self.0.read_chosen(path, max)
    }
}

#[test]
fn a_locked_keychain_leaves_sign_out_available_to_retry() {
    use au_contracts::engine::{LoginService, LoginState, LoginStatus, SettingsIntent};

    let app = App::with(Arc::new(Locked(FakePlatform::new())));
    let service = LoginService::ListenBrainz;
    let login = LoginStatus {
        service,
        state: LoginState::On {
            name: "listener".into(),
        },
    };
    let cx = app.engine.cx(Part::Scrobble);
    cx.slices
        .settings
        .update(|settings| settings.logins = vec![login.clone()]);
    app.engine
        .dispatch(Intent::Settings(SettingsIntent::Logout { service }));
    app.rt.run_until_idle();
    assert_eq!(cx.slices.settings.get().logins, [login]);
    assert_eq!(app.rt.block_on(app.engine.next_notice()).key, "spine.permission-denied");
}

#[test]
fn add_saves_secret_first() {
    let app = App::with(Arc::new(Locked(FakePlatform::new())));
    app.send(SourceIntent::Add {
        config: config("locked"),
        secret: Some(Secret::new("sample")),
    });
    assert_eq!(app.rt.block_on(app.engine.next_notice()).key, "spine.permission-denied");
    let repo = SourceRepo::new(app.db.clone());
    assert!(app.rt.block_on(repo.list()).unwrap().is_empty());
    assert!(app.engine.slices().sources.borrow().sources.is_empty());
    // Even an insert followed by a rollback through remove_source would consume an id.
    assert_eq!(app.rt.block_on(repo.add(config("next"), 0)).unwrap(), SourceId(1));
}

#[test]
fn remove_deletes_secret_and_versions() {
    let app = App::new();
    let id = app.add("one");
    assert_eq!(app.secret(id), Some(Secret::new("sample")));
    let track = app.tracks(id)[0];
    app.engine.dispatch(Intent::Library(LibraryIntent::SetLiked {
        what: PlayTarget::Tracks(vec![track]),
        on: true,
    }));
    app.rt.run_until_idle();
    let cx = app.engine.cx(Part::Downloads);
    let mut job = cx.source_work(id).unwrap();
    app.send(SourceIntent::Remove { id });
    assert!(cx.source_work(id).is_err());
    assert!(cx.providers.get(id).is_none());
    app.rt.block_on(job.changed()).unwrap();
    let repo = SourceRepo::new(app.db.clone());
    assert!(app.rt.block_on(repo.get(id)).is_ok(), "still draining downloads");
    drop(job);
    app.rt.run_until_idle();
    assert!(app.secret(id).is_none());
    assert!(app.engine.slices().sources.borrow().sources.is_empty());
    let kept = app.rt.block_on(LibraryRepo::new(app.db.clone()).track(track)).unwrap();
    assert!(kept.state.liked);
    assert!(kept.versions.is_empty());
    assert_eq!(app.rt.block_on(repo.get(id)).unwrap_err().code, ErrorCode::NotFound);
    let slow = app.add("slow");
    assert!(matches!(app.status(slow).state, SourceState::Syncing { .. }));
    app.send(SourceIntent::Remove { id: slow });
    assert!(app.engine.slices().sources.borrow().sources.is_empty());
    app.rt.advance_ms(20_000);
    assert!(app.rt.block_on(repo.list()).unwrap().is_empty());
    app.quiet();
}

#[test]
fn playing_song_ends_in_peace() {
    for remove in [false, true] {
        let app = App::new();
        let id = app.add("one");
        app.play(app.tracks(id));
        let play = app.engine.slices().playback.borrow().play;
        let before = app.provider(id).calls();
        app.send(if remove {
            SourceIntent::Remove { id }
        } else {
            SourceIntent::SetEnabled { id, on: false }
        });
        assert_eq!(app.engine.slices().playback.borrow().play, play);
        assert_eq!(app.engine.slices().playback.borrow().status, PlayStatus::Playing);
        assert!(app.engine.cx(Part::Playback).providers.get(id).is_none());
        app.audio.finish_current();
        app.rt.run_until_idle();
        assert_ne!(app.engine.slices().playback.borrow().status, PlayStatus::Playing);
        assert_eq!(app.provider(id).calls(), before);
    }
}

#[test]
fn scan_can_be_cancelled() {
    let app = App::new();
    let id = app.add("slow");
    assert!(matches!(app.status(id).state, SourceState::Syncing { .. }));
    app.send(SourceIntent::CancelScan { id });
    assert_eq!(app.status(id).state, SourceState::Idle);
    app.rt.advance_ms(11_000);
    assert!(app.tracks(id).is_empty());
    assert!(
        app.rt
            .block_on(SourceRepo::new(app.db.clone()).cursor(id))
            .unwrap()
            .is_none()
    );
    app.send(SourceIntent::Rescan { id, full: true });
    app.rt.advance_ms(10_000);
    assert_eq!(app.status(id).tracks, 2);
    app.quiet();
}

#[test]
fn live_search_asks_one_source() {
    let app = App::new();
    let slow = app.add("slow live");
    let fast = app.add("live");
    let search = |source| {
        app.engine.query(Query::SearchSource {
            source,
            text: "live".into(),
            limit: 700,
        })
    };
    let provider = app.provider(slow);
    let refs = Arc::strong_count(&provider);
    let waiting = search(slow);
    app.rt.run_until_idle();
    assert!(Arc::strong_count(&provider) > refs);
    let now = app.rt.mono_ms();
    let QueryResult::Live(hits) = app.rt.block_on(search(fast)).unwrap() else {
        panic!()
    };
    assert_eq!(app.rt.mono_ms(), now);
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().all(|hit| hit.known.is_none()));
    assert_eq!(provider.calls(), ["search 500"]);
    assert_eq!(app.provider(fast).calls(), ["search 500"]);
    drop(waiting);
    app.rt.run_until_idle();
    assert_eq!(Arc::strong_count(&provider), refs);
    app.engine.dispatch(Intent::Library(LibraryIntent::SetLiked {
        what: PlayTarget::Remote {
            source: fast,
            items: vec![hits[1].track.clone()],
        },
        on: true,
    }));
    app.rt.run_until_idle();
    let QueryResult::Live(hits) = app.rt.block_on(search(fast)).unwrap() else {
        panic!()
    };
    assert!(hits[0].known.is_none());
    assert!(hits[1].known.as_ref().unwrap().state.liked);
    app.provider(fast).go_offline(true);
    assert_eq!(app.rt.block_on(search(fast)).unwrap_err().code, ErrorCode::Offline);
    app.quiet();
}

#[test]
fn toggle_updates_lists_and_queue() {
    let app = App::new();
    let first = app.add("first");
    let second = app.add("second");
    let songs = app.tracks(first);
    // This case checks preservation of an explicit queue, independent of library autoplay.
    app.engine
        .dispatch(Intent::Settings(au_contracts::engine::SettingsIntent::Set {
            key: au_contracts::engine::SettingKey::PlaybackAutoplay,
            value: serde_json::json!(false),
        }));
    app.rt.run_until_idle();
    let other = app.tracks(second)[0];
    app.play(vec![songs[0], other, songs[1]]);
    assert_eq!(app.engine.slices().library.borrow().tracks, 4);
    app.send(SourceIntent::SetEnabled { id: second, on: false });
    assert_eq!(app.engine.slices().library.borrow().tracks, 2);
    app.audio.finish_current();
    app.rt.run_until_idle();
    assert_eq!(
        app.engine.slices().playback.borrow().track.as_ref().unwrap().id,
        songs[1]
    );
    assert_eq!(app.engine.slices().queue.borrow().count, 3);
    app.send(SourceIntent::SetEnabled { id: second, on: true });
    assert_eq!(app.engine.slices().library.borrow().tracks, 4);
    assert_eq!(app.engine.slices().queue.borrow().count, 3);
    assert!(app.tracks(second).contains(&other));
}

#[test]
fn saved_credentials_stay_with_the_saved_server_and_account() {
    let app = App::new();
    let id = app.add("one");
    let mut config = app.status(id).config;
    let probe = |config| {
        app.rt
            .block_on(app.engine.query(Query::TestSource { config, secret: None }))
    };
    assert!(probe(config.clone()).is_ok());
    config.base_url = Some("https://another.example.test".into());
    assert_eq!(probe(config.clone()).err().unwrap().code, ErrorCode::Unauthorized);
    app.send(SourceIntent::Update { config, secret: None });
    let mut config = app.status(id).config;
    assert_eq!(config.base_url.as_deref(), Some("https://music.example.com"));
    config.username = Some("someone-else".into());
    assert_eq!(probe(config).err().unwrap().code, ErrorCode::Unauthorized);
}

#[test]
fn address_is_cleaned() {
    let app = App::new();
    let id = app.add("one");
    assert_eq!(
        app.status(id).config.base_url.as_deref(),
        Some("https://music.example.com")
    );
    for suffix in ["rest/", "web"] {
        let mut cfg = app.status(id).config;
        cfg.base_url = Some(format!("music.example.com:4040/music/{suffix}"));
        app.send(SourceIntent::Update {
            config: cfg,
            secret: Some(Secret::new("sample")),
        });
        assert_eq!(
            app.status(id).config.base_url.as_deref(),
            Some("https://music.example.com:4040/music")
        );
    }
    let mut cfg = config("two");
    cfg.base_url = Some("http://192.168.1.2/".into());
    let QueryResult::SourceHealth(health) = app.probe(cfg.clone()).unwrap() else {
        panic!()
    };
    assert!(health.warning.is_none());
    cfg.base_url = Some("http://music.example.com/".into());
    let QueryResult::SourceHealth(health) = app.probe(cfg.clone()).unwrap() else {
        panic!()
    };
    assert!(health.warning.is_some());
    app.quiet();
    app.send(SourceIntent::Add {
        config: cfg,
        secret: Some(Secret::new("sample")),
    });
    assert_eq!(app.rt.block_on(app.engine.next_notice()).level, NoticeLevel::Warning);
    let mut invalid = config("bad");
    invalid.base_url = Some("https://user:sample@music.example.com/?token=sample".into());
    let error = app.probe(invalid).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert!(!error.message.contains("sample"));
}

#[test]
fn network_back_retries_an_offline_scan() {
    let platform = FakePlatform::new();
    let app = App::with(platform.clone());
    let id = app.add("server");
    let server = app.provider(id);
    platform.set_network(Network::Offline);
    server.go_offline(true);
    app.send(SourceIntent::Rescan { id, full: false });
    assert_eq!(app.status(id).state, SourceState::Offline);
    server.put(library(17, 3).pop().unwrap());
    server.go_offline(false);
    platform.set_network(Network::Unmetered);
    app.rt.run_until_idle();
    assert_eq!(app.status(id).state, SourceState::Idle);
    assert_eq!(app.status(id).tracks, 3);
    assert_eq!(app.engine.slices().library.borrow().tracks, 3);
    assert_eq!(server.calls(), ["scan", "scan", "scan"]);
    app.quiet();
}

#[test]
fn remote_cover_shares_the_library_cache() {
    let app = App::new();
    let source = app.add("live");
    let provider = app.provider(source);
    provider.fail_next(CoreError::new(ErrorCode::NotFound, "no artwork"));
    let remote = Query::RemoteCover {
        source,
        key: "art".into(),
        px: 96,
    };
    assert_eq!(
        app.rt.block_on(app.engine.query(remote)).unwrap_err().code,
        ErrorCode::NotFound
    );
    let media = au_store::media::MediaRepo::new(app.db.clone());
    let id = app.rt.block_on(media.cover_by_key(source, "art")).unwrap().unwrap();
    // The negative cache is shared across both query routes and every size.
    let cover = Query::Cover { id, px: 512 };
    assert_eq!(
        app.rt.block_on(app.engine.query(cover)).unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(provider.calls(), ["cover 1024"]);
    app.quiet();
}

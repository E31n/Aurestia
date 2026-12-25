//! Consent, persistence and cancellation on the playing song.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use au_contracts::engine::{
    EngineApi, Intent, LoginService, LyricsIntent, LyricsSlice, PlayStatus, SettingKey, SettingsIntent, TrackFilter,
    TrackSort,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::lyrics::{LyricsFormat, LyricsOrigin, LyricsState};
use au_contracts::model::Track;
use au_contracts::platform::{Secret, Service};
use au_contracts::provider::{SourceConfig, SourceKind};
use au_contracts::rt::BoxFut;
use au_engine::spine::Part;
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_net::http::{BodyStream, Net, NetConfig, Request, Transport, TransportRequest};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::media::{MediaRepo, StoredLyrics};
use au_store::settings::SettingsRepo;
use au_store::sources::SourceRepo;
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeRuntime, FixtureServer, Route, START, library};
use serde_json::json;
use url::Url;

struct TransportFixture {
    net: Arc<Net>,
    server: FixtureServer,
    calls: AtomicUsize,
    hang: bool,
    cancelled: AtomicBool,
}

struct Pending<'a>(&'a AtomicBool);

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Transport for TransportFixture {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        if request.service == Service::Art {
            // The picture of the lobby is not what these tests are about.
            return Box::pin(async { Err(CoreError::new(ErrorCode::Offline, "no pictures here")) });
        }
        assert_eq!(request.service, Service::Translate);
        assert_eq!(request.url.host_str(), Some("api.mymemory.translated.net"));
        let query: Vec<_> = request.url.query_pairs().collect();
        assert_eq!(query.len(), 2);
        assert_eq!(query[0].1, "紙の観測所");
        assert_eq!(query[1].1, "ja|en");
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            if self.hang {
                let _pending = Pending(&self.cancelled);
                std::future::pending::<()>().await;
            }
            let url = Url::parse(&format!("{}/answer", self.server.url())).unwrap();
            self.net.open(Request::get(url, Service::Translate)).await
        })
    }
}

struct Kit {
    engine: Engine,
    rt: Arc<FakeRuntime>,
    http: Arc<TransportFixture>,
    songs: Vec<Track>,
}

impl Kit {
    async fn new(hang: bool, always: bool) -> Self {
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
        let config = SourceConfig {
            id: SourceId(0),
            kind: SourceKind::Local,
            name: "Fixture".into(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: json!({}),
        };
        let source = rt.block_on(SourceRepo::new(db.clone()).add(config, START)).unwrap();
        let tracks = library(17, 2)
            .iter()
            .map(|song| au_library::matching::key_track(source, song, None))
            .collect();
        let repo = LibraryRepo::new(db.clone());
        rt.block_on(repo.upsert(source, tracks)).unwrap();
        let songs = rt
            .block_on(repo.tracks(TrackFilter::All, TrackSort::default(), 0, 2))
            .unwrap()
            .items;
        assert_eq!(songs.len(), 2);
        let media = MediaRepo::new(db.clone());
        for (song, text) in songs.iter().zip(["紙の観測所", "錫の雲"]) {
            rt.block_on(media.save_lyrics(StoredLyrics {
                track: song.id,
                origin: LyricsOrigin::User,
                lang: None,
                format: LyricsFormat::EnhancedLrc,
                body: format!("[00:01.00]<00:01.00>{text}<00:03.00>"),
                lines: Vec::new(),
                chosen: true,
                offset_ms: 35,
                fetched_at: START,
            }))
            .unwrap();
        }
        rt.block_on(SettingsRepo::new(db.clone()).set(SettingKey::LyricsTranslateAlways, json!(always)))
            .unwrap();
        let response = json!({"responseData":{"translatedText":"A paper observatory"},"responseStatus":200});
        let route = Route::new("/answer", response.to_string().into_bytes()).kind("application/json");
        let http = Arc::new(TransportFixture {
            net: Net::new(NetConfig::new(), rt.clone()),
            server: FixtureServer::start(vec![route]).await,
            calls: AtomicUsize::new(0),
            hang,
            cancelled: AtomicBool::new(false),
        });
        let net = Net::new(
            NetConfig {
                transport: Some(http.clone()),
                ..Default::default()
            },
            rt.clone(),
        );
        let engine = EngineBuilder {
            rt: rt.clone(),
            platform: FakePlatform::new(),
            files: FakeFiles::new(),
            db: Some(db),
            net: Some(net),
            audio: FakeAudio::new(rt.clone()),
            factories: ProviderFactories::new(),
            hooks: Hooks::default(),
        }
        .build();
        rt.block_on(engine.ready());
        Self {
            engine,
            rt,
            http,
            songs,
        }
    }

    fn lyrics(&self) -> LyricsSlice {
        (**self.engine.slices().lyrics.borrow()).clone()
    }

    async fn until(&self, ready: impl Fn(&LyricsSlice) -> bool) {
        for _ in 0..500 {
            self.rt.run_until_idle();
            if ready(&self.lyrics()) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        panic!("lyrics did not settle");
    }

    async fn play(&self, index: usize) {
        let song = self.songs[index].clone();
        self.engine.cx(Part::Playback).slices.playback.update(|slice| {
            slice.play += 1;
            slice.status = PlayStatus::Playing;
            slice.track = Some(song.clone());
        });
        self.until(|s| s.track == Some(song.id) && s.state == LyricsState::Ready)
            .await;
    }

    fn press(&self) {
        self.engine.dispatch(Intent::Lyrics(LyricsIntent::Translate));
        self.rt.run_until_idle();
    }

    fn calls(&self) -> usize {
        self.http.calls.load(Ordering::SeqCst)
    }
}

fn translated(slice: &LyricsSlice) -> bool {
    !slice.translating
        && slice.layers.translation
        && slice.doc.as_ref().and_then(|doc| doc.lines[0].translation.as_deref()) == Some("A paper observatory")
}

#[tokio::test]
async fn button_translates_once() {
    let kit = Kit::new(false, false).await;
    kit.play(0).await;
    kit.press();
    kit.press();
    kit.until(translated).await;
    assert_eq!(kit.lyrics().offset_ms, 35);
    kit.play(1).await;
    kit.play(0).await;
    kit.until(|slice| slice.doc.as_ref().is_some_and(|doc| doc.lines[0].translation.is_some()))
        .await;
    kit.press();
    kit.until(translated).await;
    assert_eq!(kit.calls(), 1);
}

#[tokio::test]
async fn song_change_cancels() {
    let kit = Kit::new(true, false).await;
    kit.play(0).await;
    kit.press();
    kit.until(|slice| slice.translating && kit.calls() == 1).await;
    kit.play(1).await;
    assert!(kit.http.cancelled.load(Ordering::SeqCst));
    assert!(!kit.lyrics().translating);
    assert!(kit.lyrics().doc.unwrap().lines[0].translation.is_none());
    assert_eq!(kit.calls(), 1);
}

#[tokio::test]
async fn nothing_leaves_without_asking() {
    let kit = Kit::new(false, false).await;
    kit.play(0).await;
    kit.rt.advance_ms(60_000);
    kit.play(1).await;
    kit.rt.advance_ms(60_000);
    assert_eq!(kit.calls(), 0);
    assert!(!kit.lyrics().translating);
}

#[tokio::test]
async fn always_translates_the_playing_song() {
    let kit = Kit::new(false, true).await;
    kit.play(0).await;
    kit.until(translated).await;
    assert_eq!(kit.calls(), 1);
}

#[tokio::test]
async fn translation_login_uses_the_keychain() {
    let kit = Kit::new(false, false).await;
    let secrets = kit.engine.cx(Part::Lyrics).platform.secrets();
    let service = LoginService::Translate;
    let secret = Some(Secret::new("fixture-key"));
    kit.engine.dispatch(Intent::Settings(SettingsIntent::Login {
        service,
        secret: secret.clone(),
    }));
    kit.rt.run_until_idle();
    assert_eq!(secrets.get("login:translate").await.unwrap(), secret);
    kit.engine
        .dispatch(Intent::Settings(SettingsIntent::Logout { service }));
    kit.rt.run_until_idle();
    assert!(secrets.get("login:translate").await.unwrap().is_none());
}

//! Several queues through the same player, store and query router as the app.
#![cfg(test)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use au_contracts::engine::{
    EngineApi, Intent, PlayStatus, PlayTarget, PlaybackIntent, PlaybackSlice, Query, QueryResult, QueueIntent,
    QueuePage, QueueSlice, RepeatMode, ShuffleMode, Start,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{QueueId, SourceId, TrackId};
use au_contracts::provider::{SourceConfig, SourceKind};
use au_contracts::rt::BoxFut;
use au_engine::spine::{Event, Part};
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_library::matching::key_track;
use au_net::http::{BodyStream, Net, NetConfig, Transport, TransportRequest};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::queues::QueueRepo;
use au_store::sources::SourceRepo;
use au_testkit::{AudioCall, FakeAudio, FakeFiles, FakePlatform, FakeProvider, FakeRuntime, START, library};

// Start the real lyrics and download listeners without letting a request leave the test.
struct Offline;

impl Transport for Offline {
    fn execute(&self, _: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        Box::pin(async { Err(CoreError::new(ErrorCode::Offline, "test is offline")) })
    }
}

struct Player {
    rt: Arc<FakeRuntime>,
    db: Db,
    audio: Arc<FakeAudio>,
    engine: Engine,
    ids: Vec<TrackId>,
    provider: Arc<FakeProvider>,
}

impl Player {
    fn new() -> Self {
        let rt = FakeRuntime::new();
        let cfg = DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        };
        let db = rt.block_on(Db::open(cfg, rt.clone())).unwrap();
        let config = SourceConfig {
            id: SourceId(0),
            kind: SourceKind::Local,
            name: "Songs".into(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: serde_json::json!({}),
        };
        let source = rt.block_on(SourceRepo::new(db.clone()).add(config, START)).unwrap();
        let mut tracks = library(17, 12);
        for (index, track) in tracks.iter_mut().enumerate() {
            track.title = format!("Song {index}");
            track.duration_ms = 200_000;
        }
        let repo = LibraryRepo::new(db.clone());
        let keyed = tracks.iter().map(|track| key_track(source, track, None)).collect();
        rt.block_on(repo.upsert(source, keyed)).unwrap();
        let items = tracks.iter().map(|track| track.item.clone()).collect();
        let ids = rt.block_on(repo.item_tracks(source, items)).unwrap();
        let provider = Arc::new(FakeProvider::with(tracks).id(source));
        Self::open(rt, db, ids, provider)
    }

    fn open(rt: Arc<FakeRuntime>, db: Db, ids: Vec<TrackId>, provider: Arc<FakeProvider>) -> Self {
        let audio = FakeAudio::new(rt.clone());
        let config = NetConfig {
            transport: Some(Arc::new(Offline)),
            ..NetConfig::default()
        };
        let engine = EngineBuilder {
            rt: rt.clone(),
            platform: FakePlatform::new(),
            files: FakeFiles::new(),
            db: Some(db.clone()),
            net: Some(Net::new(config, rt.clone())),
            audio: audio.clone(),
            factories: ProviderFactories::new(),
            hooks: Hooks::default(),
        }
        .build();
        // Startup can resolve an unfinished song as soon as the last ready hold drops.
        engine.cx(Part::Playback).providers.put(provider.clone());
        rt.block_on(engine.ready());
        rt.run_until_idle();
        Self {
            rt,
            db,
            audio,
            engine,
            ids,
            provider,
        }
    }

    fn restart(self) -> Self {
        self.rt.block_on(self.engine.shutdown());
        drop(self.engine);
        Self::open(self.rt, self.db, self.ids, self.provider)
    }

    fn queue(&self) -> Arc<QueueSlice> {
        self.engine.slices().queue.borrow().clone()
    }

    fn now(&self) -> Arc<PlaybackSlice> {
        self.engine.slices().playback.borrow().clone()
    }

    fn change(&self, intent: QueueIntent) {
        self.engine.dispatch(Intent::Queue(intent));
        self.rt.run_until_idle();
    }

    fn press(&self, intent: PlaybackIntent) {
        self.engine.dispatch(Intent::Playback(intent));
        self.rt.run_until_idle();
    }

    fn play(&self, ids: &[TrackId]) {
        self.change(QueueIntent::Play {
            what: PlayTarget::Tracks(ids.to_vec()),
            start: Start::First,
            shuffle: None,
        });
        assert_eq!(self.now().status, PlayStatus::Playing);
    }

    fn create(&self, name: &str) -> QueueId {
        let old = self.queue().active;
        self.change(QueueIntent::Create {
            name: name.into(),
            icon: "run".into(),
        });
        self.rt.advance_ms(30);
        assert_ne!(self.queue().active, old);
        self.queue().active
    }

    fn switch(&self, queue: QueueId) {
        self.change(QueueIntent::Switch { queue });
        self.rt.advance_ms(30);
        assert_eq!(self.queue().active, queue);
    }

    fn page(&self, queue: QueueId, offset: u32, limit: u32) -> QueuePage {
        let query = Query::Queue {
            queue: Some(queue),
            offset,
            limit,
        };
        let QueryResult::Queue(page) = self.rt.block_on(self.engine.query(query)).unwrap() else {
            panic!("expected queue");
        };
        page
    }
}

#[test]
fn each_queue_keeps_everything() {
    let p = Player::new();
    let album = p.queue().active;
    p.change(QueueIntent::Play {
        what: PlayTarget::Tracks(p.ids[..8].to_vec()),
        start: Start::Place { index: 3 },
        shuffle: Some(ShuffleMode::Tracks),
    });
    p.change(QueueIntent::SetRepeat { mode: RepeatMode::All });
    p.press(PlaybackIntent::SetSpeed { value: 1.25 });
    p.rt.advance_ms(13_000);
    let order = p.page(album, 0, 8).items;
    let gym = p.create("Gym");
    assert_eq!(p.now().dsp.speed, 1.0);
    p.play(&p.ids[8..]);
    p.press(PlaybackIntent::Next);
    p.press(PlaybackIntent::SetSpeed { value: 0.75 });
    p.press(PlaybackIntent::SetVolume { value: 0.4 });
    p.change(QueueIntent::SetRepeat { mode: RepeatMode::One });
    p.rt.advance_ms(7_000);
    p.switch(album);
    assert_eq!(p.now().dsp.volume, 0.4);
    assert_eq!(p.queue().current.as_ref().unwrap().track, p.ids[3]);
    assert_eq!(p.page(album, 0, 8).items, order);
    p.press(PlaybackIntent::SetSpeed { value: 1.5 });
    p.rt.advance_ms(2_000);
    let p = p.restart();
    assert_eq!(p.queue().active, album);
    assert_eq!(p.now().status, PlayStatus::Playing);
    assert_eq!(p.now().track.as_ref().unwrap().id, p.ids[3]);
    assert!(p.now().position_ms.abs_diff(19_250) <= 1_000);
    assert_eq!(p.now().dsp.speed, 1.5);
    assert_eq!(
        (p.queue().shuffle, p.queue().repeat),
        (ShuffleMode::Tracks, RepeatMode::All)
    );
    assert_eq!(p.page(album, 0, 8).items, order);
    let summary = p.queue().queues.iter().find(|q| q.id == gym).unwrap().clone();
    assert_eq!(
        (summary.name.as_str(), summary.icon.as_str(), summary.count),
        ("Gym", "run", 4)
    );
    assert_eq!(summary.current_title.as_deref(), Some("Song 9"));
    assert!(summary.position_ms.abs_diff(5_250) <= 1_000);
    assert_eq!(summary.speed, 0.75);
    p.press(PlaybackIntent::Pause);
    p.switch(gym);
    assert_eq!(p.now().status, PlayStatus::Paused);
    assert_eq!(p.now().track.as_ref().unwrap().id, p.ids[9]);
    assert!(p.now().position_ms.abs_diff(5_250) <= 1_000);
    assert_eq!(p.now().dsp.speed, 0.75);
    assert_eq!(
        (p.queue().shuffle, p.queue().repeat),
        (ShuffleMode::Off, RepeatMode::One)
    );
    assert_eq!(p.page(album, 2, 3).items, order[2..5]);
    assert_eq!(p.queue().active, gym);
}

#[test]
fn switching_while_playing() {
    let p = Player::new();
    let album = p.queue().active;
    p.play(&p.ids[..3]);
    p.press(PlaybackIntent::Next);
    p.rt.advance_ms(8_000);
    p.create("Gym");
    p.play(&p.ids[4..7]);
    let mut events = p.engine.cx(Part::Queues).listen();
    let before = p.audio.calls().len();
    p.change(QueueIntent::Switch { queue: album });
    p.audio.finish_current(); // a late end during the fade belongs to the old load
    p.rt.advance_ms(29);
    let calls = p.audio.calls();
    assert!(calls[before..].contains(&AudioCall::Pause));
    assert!(
        !calls[before..]
            .iter()
            .any(|call| matches!(call, AudioCall::Stop | AudioCall::Load { .. }))
    );
    p.rt.advance_ms(1);
    assert_eq!(p.queue().active, album);
    assert_eq!(p.now().status, PlayStatus::Playing);
    assert_eq!(p.now().track.as_ref().unwrap().id, p.ids[1]);
    let calls = p.audio.calls();
    assert!(calls[before..].contains(&AudioCall::Preload(None)));
    assert!(calls[before..].iter().any(|call| matches!(call,
        AudioCall::Load { item, start_ms: 8_000, autoplay: true } if item.track == p.ids[1]
    )));
    while let Ok(event) = events.try_recv() {
        assert!(!matches!(event, Event::PlayEnded { .. } | Event::QueueEnded));
    }
    assert_eq!(p.engine.slices().lyrics.borrow().track, Some(p.ids[1]));
    let paused = p.queue().queues.iter().find(|q| q.id != album).unwrap().clone();
    assert_eq!(paused.current_title.as_deref(), Some("Song 4"));
    assert_eq!(paused.count, 3);
}

#[test]
fn play_something_new_uses_the_active_queue() {
    let p = Player::new();
    let first = p.queue().active;
    p.play(&p.ids[..2]);
    // The menu can dispatch Create and Play together.
    p.engine.dispatch(Intent::Queue(QueueIntent::Create {
        name: "Gym".into(),
        icon: "run".into(),
    }));
    p.engine.dispatch(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Tracks(p.ids[2..5].to_vec()),
        start: Start::First,
        shuffle: None,
    }));
    p.rt.advance_ms(30);
    let second = p.queue().active;
    assert_ne!(first, second);
    assert_eq!(p.queue().count, 3);
    p.play(&p.ids[5..9]);
    p.change(QueueIntent::Rename {
        queue: first,
        name: "Album".into(),
    });
    assert_eq!(p.queue().queues[0].name, "Album");
    assert_eq!(p.queue().active, second);
    assert_eq!(p.queue().count, 4);
    assert_eq!(p.page(first, 0, 5).total, 2);
    assert_eq!(p.page(first, 1, 1).items[0].track, p.ids[1]);
    let p = p.restart();
    assert_eq!(p.queue().queues[0].name, "Album");
    assert_eq!(p.queue().active, second);
}

#[test]
fn delete_active_switches_first() {
    let p = Player::new();
    let first = p.queue().active;
    p.play(&p.ids[..2]);
    let second = p.create("Gym");
    p.play(&p.ids[4..6]);
    p.change(QueueIntent::Delete { queue: second });
    assert_eq!(p.rt.block_on(QueueRepo::new(p.db.clone()).load_all()).unwrap().len(), 2);
    p.rt.advance_ms(30);
    assert_eq!(p.queue().active, first);
    assert_eq!(p.queue().queues.len(), 1);
    assert_eq!(p.now().track.as_ref().unwrap().id, p.ids[0]);
    let query = Query::Queue {
        queue: Some(second),
        offset: 0,
        limit: 1,
    };
    assert_eq!(
        p.rt.block_on(p.engine.query(query)).unwrap_err().code,
        ErrorCode::NotFound
    );
    p.change(QueueIntent::Delete { queue: first });
    assert_eq!(p.queue().queues.len(), 1);
    assert_eq!(p.restart().queue().active, first);
}

#[test]
fn switch_waits_for_the_edits_before_it() {
    let p = Player::new();
    let first = p.queue().active;
    let second = p.create("Gym");
    p.play(&p.ids[3..5]);
    p.engine
        .dispatch(Intent::Playback(PlaybackIntent::SeekBy { delta_ms: 32_000 }));
    p.engine.dispatch(Intent::Queue(QueueIntent::Append {
        what: PlayTarget::Tracks(vec![p.ids[7]]),
    }));
    p.switch(first);
    let p = p.restart();
    let page = p.page(second, 0, 3);
    assert_eq!(page.total, 3);
    assert_eq!(page.items[2].track, p.ids[7]);
    p.switch(second);
    assert_eq!(p.now().position_ms, 32_000);
}

#[test]
fn twenty_queues_of_5000() {
    let p = Player::new();
    let first = p.queue().active;
    let ids: Vec<_> = p.ids.iter().copied().cycle().take(5_000).collect();
    for index in 0..20 {
        if index > 0 {
            p.create(&format!("Queue {index}"));
        }
        p.play(&ids);
        p.press(PlaybackIntent::Pause);
    }
    assert!(p.queue().queues.iter().all(|queue| queue.count == 5_000));
    assert_eq!(p.queue().queues.len(), 20);
    let started = Instant::now();
    p.change(QueueIntent::Switch { queue: first });
    let elapsed = started.elapsed();
    assert_eq!(p.queue().active, first);
    assert_eq!(p.queue().count, 5_000);
    assert!(elapsed < Duration::from_millis(50), "switch took {elapsed:?}");
}

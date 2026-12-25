//! Practice controls through the real player, session and store, with a manual clock and a silent backend.
#![cfg(test)]

use std::sync::Arc;

use au_contracts::audio::Span;
use au_contracts::engine::{
    EngineApi, Intent, LibraryIntent, PlayStatus, PlayTarget, PlaybackIntent, PlaybackSlice, QueueIntent, RepeatMode,
    SleepMode, Start,
};
use au_contracts::ids::{QueueId, SourceId, TrackId};
use au_contracts::lyrics::{LyricLine, LyricWord, Voice};
use au_contracts::model::Trim;
use au_contracts::provider::{SourceConfig, SourceKind};
use au_engine::handlers::practice::loop_of_lines;
use au_engine::spine::Part;
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_library::matching::key_track;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::sources::SourceRepo;
use au_testkit::{AudioCall, FakeAudio, FakeFiles, FakePlatform, FakeProvider, FakeRuntime, START, library};

struct World {
    rt: Arc<FakeRuntime>,
    audio: Arc<FakeAudio>,
    db: Db,
    engine: Engine,
    ids: Vec<TrackId>,
    provider: Arc<FakeProvider>,
}

impl World {
    fn new() -> Self {
        let rt = FakeRuntime::new();
        let config = DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        };
        let db = rt.block_on(Db::open(config, rt.clone())).unwrap();
        let source = SourceConfig {
            id: SourceId(0),
            kind: SourceKind::Local,
            name: "Practice".into(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: serde_json::json!({}),
        };
        let id = rt.block_on(SourceRepo::new(db.clone()).add(source, START)).unwrap();
        let mut songs = library(17, 3);
        for (i, song) in songs.iter_mut().enumerate() {
            song.title = format!("Exercise {i}");
            song.duration_ms = 200_000;
        }
        let repo = LibraryRepo::new(db.clone());
        let keyed = songs.iter().map(|song| key_track(id, song, None)).collect();
        rt.block_on(repo.upsert(id, keyed)).unwrap();
        let items = songs.iter().map(|song| song.item.clone()).collect();
        let ids = rt.block_on(repo.item_tracks(id, items)).unwrap();
        Self::open(rt, db, ids, Arc::new(FakeProvider::with(songs).id(id)))
    }

    fn open(rt: Arc<FakeRuntime>, db: Db, ids: Vec<TrackId>, provider: Arc<FakeProvider>) -> Self {
        let audio = FakeAudio::new(rt.clone());
        let engine = EngineBuilder {
            rt: rt.clone(),
            platform: FakePlatform::new(),
            files: FakeFiles::new(),
            db: Some(db.clone()),
            net: None,
            audio: audio.clone(),
            factories: ProviderFactories::new(),
            hooks: Hooks::default(),
        }
        .build();
        rt.block_on(engine.ready());
        rt.run_until_idle();
        engine.cx(Part::Playback).providers.put(provider.clone());
        Self {
            rt,
            audio,
            db,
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

    fn now(&self) -> Arc<PlaybackSlice> {
        self.engine.slices().playback.borrow().clone()
    }

    fn queue(&self) -> QueueId {
        self.engine.slices().queue.borrow().active
    }

    fn send(&self, intent: Intent) {
        self.engine.dispatch(intent);
        self.rt.run_until_idle();
    }

    fn press(&self, intent: PlaybackIntent) {
        self.send(Intent::Playback(intent));
    }

    fn play(&self) {
        self.send(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(self.ids.clone()),
            start: Start::First,
            shuffle: None,
        }));
        assert_eq!(self.now().status, PlayStatus::Playing);
    }

    fn finish(&self) {
        self.audio.finish_current();
        self.rt.run_until_idle();
    }

    fn volume(&self) -> f32 {
        self.audio
            .calls()
            .iter()
            .rev()
            .find_map(|call| match call {
                AudioCall::Dsp(dsp) => Some(dsp.volume),
                _ => None,
            })
            .unwrap()
    }

    fn sleep(&self, mode: SleepMode) {
        self.press(PlaybackIntent::Sleep { mode });
    }
}

#[test]
fn loop_from_two_lyric_lines() {
    let first = LyricLine {
        start_ms: 900,
        end_ms: 2_500,
        text: "One".into(),
        words: vec![LyricWord {
            start_ms: 1_200,
            end_ms: 2_500,
            from: 0,
            to: 3,
        }],
        voice: Voice::Main,
        ruby: vec![],
        romanized: None,
        translation: None,
    };
    let last = LyricLine {
        start_ms: 2_600,
        end_ms: 4_000,
        text: "Two".into(),
        words: vec![],
        ..first.clone()
    };
    let w = World::new();
    w.play();
    let span = loop_of_lines(&first, &last, w.now().duration_ms);
    assert_eq!(
        span,
        Span {
            start_ms: 1_050,
            end_ms: 4_000
        }
    );
    assert_eq!(
        loop_of_lines(&last, &last, 3_500),
        Span {
            start_ms: 2_450,
            end_ms: 3_500
        }
    );
    assert_eq!(
        loop_of_lines(
            &LyricLine {
                start_ms: 50,
                ..last.clone()
            },
            &last,
            4_000
        )
        .start_ms,
        0
    );
    w.press(PlaybackIntent::SetLoop { range: Some(span) });
    assert_eq!(w.now().loop_range, Some(span));
    assert!(w.audio.calls().contains(&AudioCall::Loop(Some(span))));
    assert_eq!(w.now().position_ms, span.start_ms);
    w.rt.advance_ms(2_950);
    assert_eq!(w.now().position_at(w.engine.mono_ms()), span.start_ms);
    w.press(PlaybackIntent::Pause);
    assert_eq!(w.now().position_ms, span.start_ms);
    w.press(PlaybackIntent::SetLoop { range: None });
    assert_eq!(w.now().loop_range, None);
    assert_eq!(w.now().position_ms, span.start_ms);
}

#[test]
fn loop_ends_with_the_song() {
    let w = World::new();
    w.play();
    let range = Some(Span {
        start_ms: 100,
        end_ms: 2_000,
    });
    w.press(PlaybackIntent::SetLoop { range });
    w.press(PlaybackIntent::Pause);
    assert_eq!(w.now().loop_range, range);
    w.press(PlaybackIntent::Play);
    w.press(PlaybackIntent::Next);
    assert_eq!(w.now().track.as_ref().unwrap().id, w.ids[1]);
    assert_eq!(w.now().loop_range, None);
    assert!(w.audio.calls().contains(&AudioCall::Loop(None)));
    w.press(PlaybackIntent::SetLoop { range });
    w.finish();
    assert_eq!(w.now().loop_range, None);
}

#[test]
fn sleep_fades_out() {
    let w = World::new();
    w.play();
    w.press(PlaybackIntent::SetVolume { value: 0.6 });
    let start = w.engine.mono_ms();
    w.sleep(SleepMode::After { minutes: 1 });
    assert_eq!(w.now().sleep.unwrap().ends_at_mono_ms, Some(start + 60_000));
    w.rt.advance_ms(40_000);
    assert_eq!(w.volume(), 0.6);
    w.rt.advance_ms(10_000);
    assert!((w.volume() - 0.3).abs() < 0.001);
    assert_eq!(w.now().dsp.volume, 0.6);
    w.press(PlaybackIntent::SetVolume { value: 0.8 });
    assert!((w.volume() - 0.4).abs() < 0.001);
    w.press(PlaybackIntent::Play);
    assert_eq!(w.volume(), 0.8);
    assert!(w.now().sleep.is_none());
    w.rt.advance_ms(11_000);
    assert_eq!(w.now().status, PlayStatus::Playing);

    w.sleep(SleepMode::After { minutes: 1 });
    w.rt.advance_ms(59_999);
    assert!(w.volume() < 0.01);
    assert_eq!(w.now().status, PlayStatus::Playing);
    w.rt.advance_ms(1);
    assert_eq!(w.now().status, PlayStatus::Paused);
    assert!(w.now().sleep.is_none());
    assert_eq!(w.volume(), 0.8);
    assert!(w.audio.calls().windows(3).any(|calls| matches!(calls,
        [AudioCall::Dsp(low), AudioCall::Pause, AudioCall::Dsp(restored)]
            if low.volume == 0.0 && restored.volume == 0.8
    )));

    w.press(PlaybackIntent::Play);
    w.sleep(SleepMode::After { minutes: 0 });
    assert_eq!(w.now().status, PlayStatus::Paused);
    w.press(PlaybackIntent::Play);
    w.press(PlaybackIntent::SetVolume { value: 0.65 });
    w.sleep(SleepMode::After { minutes: 1 });
    w.rt.advance_ms(50_000);
    assert!(w.volume() < 0.65);
    let w = w.restart();
    assert!(w.now().sleep.is_none());
    assert_eq!(w.now().dsp.volume, 0.65);
    assert_eq!(w.volume(), 0.65);
}

#[test]
fn end_of_track_and_queue() {
    let w = World::new();
    w.play();
    w.sleep(SleepMode::EndOfTrack);
    assert_eq!(w.now().sleep.unwrap().ends_at_mono_ms, None);
    w.finish();
    assert_eq!(w.now().status, PlayStatus::Idle);
    assert_eq!(w.now().track.as_ref().unwrap().id, w.ids[0]);
    assert!(w.now().sleep.is_none());
    w.press(PlaybackIntent::Play);
    w.press(PlaybackIntent::StopAfterCurrent { on: true });
    assert!(w.now().stop_after_current);
    w.finish();
    assert_eq!(w.now().status, PlayStatus::Idle);
    assert_eq!(w.now().track.as_ref().unwrap().id, w.ids[1]);
    assert!(!w.now().stop_after_current);

    w.play();
    w.send(Intent::Queue(QueueIntent::SetRepeat { mode: RepeatMode::All }));
    w.sleep(SleepMode::EndOfQueue);
    for id in &w.ids {
        assert_eq!(w.now().status, PlayStatus::Playing);
        assert_eq!(w.now().sleep.unwrap().mode, SleepMode::EndOfQueue);
        assert_eq!(w.now().track.as_ref().unwrap().id, *id);
        w.finish();
    }
    assert_eq!(w.now().status, PlayStatus::Idle);
    assert!(w.now().sleep.is_none());
    assert_eq!(w.engine.slices().queue.borrow().repeat, RepeatMode::All);
}

#[test]
fn practice_speed_is_per_queue() {
    let w = World::new();
    w.play();
    let first = w.queue();
    w.press(PlaybackIntent::SetSpeed { value: 0.75 });
    w.send(Intent::Queue(QueueIntent::Create {
        name: "Rehearsal".into(),
        icon: "run".into(),
    }));
    w.rt.advance_ms(30);
    let second = w.queue();
    assert_ne!(first, second);
    assert_eq!(w.now().dsp.speed, 1.0);
    w.play();
    w.press(PlaybackIntent::SetSpeed { value: 1.25 });
    for (queue, speed) in [(first, 0.75), (second, 1.25)] {
        w.send(Intent::Queue(QueueIntent::Switch { queue }));
        w.rt.advance_ms(30);
        assert_eq!(w.queue(), queue);
        assert_eq!(w.now().dsp.speed, speed);
    }
}

#[test]
fn trim_applies_to_the_next_start() {
    let w = World::new();
    w.play();
    let track = w.ids[0];
    let repo = LibraryRepo::new(w.db.clone());
    let set = |track, trim| w.send(Intent::Library(LibraryIntent::SetTrim { track, trim }));
    let trim = Trim {
        start_ms: 10_000,
        end_ms: Some(15_000),
    };
    let play = w.now().play;
    w.rt.advance_ms(1_000);
    set(track, trim);
    assert_eq!(w.rt.block_on(repo.track(track)).unwrap().trim, trim);
    assert_eq!(w.now().play, play);
    assert_eq!(w.now().position_at(w.engine.mono_ms()), 1_000);
    assert_eq!(
        w.audio
            .calls()
            .iter()
            .filter(|call| matches!(call, AudioCall::Load { .. }))
            .count(),
        1
    );
    set(
        track,
        Trim {
            start_ms: 10_001,
            ..trim
        },
    );
    assert_eq!(w.rt.block_on(w.engine.next_notice()).key, "spine.invalid-input");
    assert_eq!(w.rt.block_on(repo.track(track)).unwrap().trim, trim);
    set(w.ids[1], trim);
    let calls = w.audio.calls();
    let next = calls
        .iter()
        .rev()
        .find_map(|call| match call {
            AudioCall::Preload(item) => Some(item.as_ref()),
            _ => None,
        })
        .flatten()
        .unwrap();
    assert_eq!((next.track, next.trim), (w.ids[1], trim));
    w.press(PlaybackIntent::Stop);
    w.press(PlaybackIntent::Play);
    let calls = w.audio.calls();
    let loaded = calls
        .iter()
        .rev()
        .find_map(|call| match call {
            AudioCall::Load { item, .. } => Some(item),
            _ => None,
        })
        .unwrap();
    assert_eq!((loaded.track, loaded.trim), (track, trim));
}

//! An engine with nothing in it but the player, and short words for what it does: `load 7a at 0` says all there is to
//! say about a call.

use std::cell::Cell;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use au_contracts::audio::{AudioBackend, AudioEvent, PlayItem, PlayToken};
use au_contracts::engine::{
    EngineApi, Intent, Notice, PlayStatus, PlaybackIntent, PlaybackSlice, QueueIntent, QueueSlice, Start,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, VersionId};
use au_contracts::provider::StreamSource;
use au_contracts::rt::{BoxFut, Runtime};
use au_engine::handlers::playback::Saved;
use au_engine::spine::{EngineCx, Event, Part};
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_testkit::{AudioCall, FakeAudio, FakeFiles, FakePlatform, FakeProvider, FakeRuntime};

use crate::shelf::{Around, Shelf, file, server, tracks};

/// Nothing was asked, told or said.
pub const NOTHING: [&str; 0] = [];

pub struct World<A = FakeAudio> {
    pub rt: Arc<FakeRuntime>,
    pub audio: Arc<A>,
    pub shelf: Arc<Shelf>,
    /// `a` and `b`, the sources 1 and 2.
    pub servers: [Arc<FakeProvider>; 2],
    pub engine: Engine,
    told: Arc<Mutex<Vec<Event>>>,
    saved: Arc<Mutex<Option<Saved>>>,
    /// So many calls of the backend were looked at.
    looked_at: Cell<usize>,
}

impl<A: AudioBackend + 'static> World<A> {
    /// With so many songs, and servers that need so long.
    pub fn with(songs: i64, needs_ms: [u64; 2], audio: impl FnOnce(Arc<FakeRuntime>) -> Arc<A>) -> Self {
        let rt = FakeRuntime::new();
        let audio = audio(rt.clone());
        let shelf = Shelf::new(&rt, songs);
        let (told, saved) = (Arc::default(), Arc::default());
        let builder = EngineBuilder {
            rt: rt.clone(),
            platform: FakePlatform::new(),
            files: FakeFiles::new(),
            db: None,
            net: None,
            audio: audio.clone(),
            factories: ProviderFactories::new(),
            hooks: Hooks::default(),
        };
        let engine = builder.build_with(Around {
            shelf: shelf.clone(),
            told: Arc::clone(&told),
            saved: Arc::clone(&saved),
        });
        let servers = [(1, needs_ms[0]), (2, needs_ms[1])].map(|(number, ms)| server(number, songs, &rt, ms));
        for server in &servers {
            engine.cx(Part::Playback).providers.put(server.clone());
        }
        rt.run_until_idle();
        Self {
            rt,
            audio,
            shelf,
            servers,
            engine,
            told,
            saved,
            looked_at: Cell::new(0),
        }
    }

    /// What the player works with.
    pub fn cx(&self) -> EngineCx {
        self.engine.cx(Part::Playback)
    }

    /// The app is closed. What there was to save when the player had stopped.
    pub fn close(&self) -> Saved {
        self.rt.block_on(self.engine.shutdown());
        self.saved.lock().unwrap().take().unwrap()
    }

    /// Everybody does what there is to do. No time passes.
    pub fn rest(&self) {
        self.rt.run_until_idle();
    }

    pub fn wait(&self, ms: u64) {
        self.rt.advance_ms(ms);
    }

    pub fn press(&self, intent: PlaybackIntent) {
        self.engine.dispatch(Intent::Playback(intent));
        self.rest();
    }

    pub fn change(&self, intent: QueueIntent) {
        self.engine.dispatch(Intent::Queue(intent));
        self.rest();
    }

    pub fn play(&self, songs: impl IntoIterator<Item = i64>) {
        self.change(QueueIntent::Play {
            what: tracks(songs),
            start: Start::First,
            shuffle: None,
        });
    }

    /// Lets go of the seek bar here.
    pub fn seek(&self, ms: u32) {
        let play = self.now().play;
        self.press(PlaybackIntent::SeekTo { ms, play, sequence: 0 });
    }

    /// Status, song and time, as the screens show them. Song 0 is none.
    pub fn stands(&self) -> (PlayStatus, i64, u32) {
        let now = self.now();
        let song = now.track.as_ref().map_or(0, |track| track.id.0);
        (now.status, song, self.position())
    }

    /// The songs behind the current one.
    pub fn next(&self) -> Vec<i64> {
        self.queue().next.iter().map(|item| item.track.0).collect()
    }

    pub fn now(&self) -> Arc<PlaybackSlice> {
        self.engine.slices().playback.borrow().clone()
    }

    pub fn queue(&self) -> Arc<QueueSlice> {
        self.engine.slices().queue.borrow().clone()
    }

    /// Where the song is, as every screen counts it.
    pub fn position(&self) -> u32 {
        self.now().position_at(self.rt.mono_ms())
    }

    /// What happened since the last time.
    pub fn events(&self) -> Vec<Event> {
        std::mem::take(&mut *self.told.lock().unwrap())
    }

    /// What happened since the last time, in words.
    pub fn told(&self) -> Vec<String> {
        let short = self.events().iter().map(event_in_short).collect::<Vec<_>>();
        short.into_iter().filter(|event| !event.is_empty()).collect()
    }

    /// What the user has read since the last time: the key, and the title of the song when it is about one.
    pub fn notices(&self) -> Vec<String> {
        let next = || at_once(self.engine.next_notice());
        std::iter::from_fn(next).map(|notice| as_read(&notice)).collect()
    }
}

impl World {
    pub fn new() -> Self {
        Self::of(60)
    }

    pub fn of(songs: i64) -> Self {
        Self::slow(songs, 0)
    }

    /// Both servers need so long for every answer.
    pub fn slow(songs: i64, needs_ms: u64) -> Self {
        let world = Self::with(songs, [needs_ms; 2], |rt| FakeAudio::new(rt));
        assert_eq!(
            world.asked(),
            ["dsp"],
            "the backend gets to know the volume before it plays anything"
        );
        world
    }

    /// What the backend was asked for since the last time.
    pub fn asked(&self) -> Vec<String> {
        let calls = self.audio.calls();
        let from = self.looked_at.replace(calls.len());
        calls[from..].iter().map(call_in_short).collect()
    }

    /// The name of what was loaded last.
    pub fn token(&self) -> PlayToken {
        let load = |call: &AudioCall| match call {
            AudioCall::Load { item, .. } => Some(item.token),
            _ => None,
        };
        self.audio.calls().iter().rev().find_map(load).unwrap()
    }

    /// The name of what was preloaded last.
    pub fn next_token(&self) -> PlayToken {
        let preload = |call: &AudioCall| match call {
            AudioCall::Preload(Some(item)) => Some(item.token),
            _ => None,
        };
        self.audio.calls().iter().rev().find_map(preload).unwrap()
    }

    /// The backend says this.
    pub fn hear(&self, event: AudioEvent) {
        self.audio.emit(event);
        self.rest();
    }

    pub fn fail(&self, token: PlayToken, code: ErrorCode) {
        let error = CoreError::new(code, "it does not play");
        self.hear(AudioEvent::Failed { token, error });
    }

    /// The backend says where it is.
    pub fn report(&self) {
        self.audio.report_position();
        self.rest();
    }

    /// The song plays to its end.
    pub fn finish(&self) {
        self.audio.finish_current();
        self.rest();
    }
}

// ---- in short -----------------------------------------------------------------------------------------------

fn name_of(item: &PlayItem) -> String {
    match &item.source {
        StreamSource::File { path } => path.trim_start_matches("/music/").into(),
        StreamSource::Http { url, .. } => url.expose().into(),
        other => format!("{other:?}"),
    }
}

fn call_in_short(call: &AudioCall) -> String {
    match call {
        AudioCall::Load {
            item,
            start_ms,
            autoplay,
        } => {
            let paused = if *autoplay { "" } else { ", paused" };
            format!("load {} at {start_ms}{paused}", name_of(item))
        }
        AudioCall::Preload(Some(item)) => format!("next {}", name_of(item)),
        AudioCall::Preload(None) => "next nothing".into(),
        AudioCall::Play => "play".into(),
        AudioCall::Pause => "pause".into(),
        AudioCall::Stop => "stop".into(),
        AudioCall::Seek { ms, .. } => format!("seek {ms}"),
        AudioCall::Dsp(_) => "dsp".into(),
        AudioCall::Output(device) => format!("output {}", device.as_deref().unwrap_or("of the system")),
        other => format!("{other:?}"),
    }
}

fn event_in_short(event: &Event) -> String {
    let name = |track: &TrackId, version: &VersionId| {
        assert_eq!(version.0 / 10, track.0, "the version belongs to the song");
        file(track.0, version.0 % 10)
    };
    match event {
        Event::PlayStarted {
            play, track, version, ..
        } => format!("{play} begins with {}", name(track, version)),
        Event::PlayEnded {
            play,
            track,
            version,
            heard_ms,
            completed,
            ..
        } => {
            let ends = if *completed { "finishes" } else { "leaves" };
            format!("{play} {ends} {}, heard {heard_ms}", name(track, version))
        }
        Event::QueueEnded => "queue ends".into(),
        // Only for the waveform, and next to every stored stream.
        Event::StreamArrived { .. } => String::new(),
        Event::StreamStored { version, path } => format!("{} is at {path}", file(version.0 / 10, version.0 % 10)),
        other => format!("{other:?}"),
    }
}

/// Every notice has a text, and everything that text needs.
fn as_read(notice: &Notice) -> String {
    let (folder, name) = notice.key.split_once('.').unwrap();
    let texts = match folder {
        "playback" => include_str!("../../src/handlers/playback/notices.en.ftl"),
        "queue" => include_str!("../../src/handlers/queue/notices.en.ftl"),
        "spine" => include_str!("../../src/spine/notices.en.ftl"),
        other => panic!("there are no texts of {other}"),
    };
    let begins = format!("{name} = ");
    let text = texts.lines().find(|line| line.starts_with(&begins));
    let text = text.unwrap_or_else(|| panic!("nobody has written a text for {}", notice.key));
    if text.contains("{ $title }") {
        format!("{} {}", notice.key, notice.args["title"])
    } else {
        notice.key.clone()
    }
}

/// `None` when it would have to wait.
fn at_once<T>(mut future: BoxFut<'static, T>) -> Option<T> {
    match future.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => Some(value),
        Poll::Pending => None,
    }
}

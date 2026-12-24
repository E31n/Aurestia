//! An engine with nothing in it but the player, and short words for what it does.
//!
//! Songs have numbers. Song 7 is `7a` at the first server and `7b` at the second one, so `load 7a at 0` says all there is
//! to say about a call.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::future::ready;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use au_contracts::audio::{AudioBackend, AudioEvent, MixPlan, PlayItem, PlayToken};
use au_contracts::engine::{
    EngineApi, Intent, ItemOrigin, Notice, PlayStatus, PlayTarget, PlaybackIntent, PlaybackSlice, QueueEntry,
    QueueIntent, QueueSlice, Start,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{ArtistId, SourceId, TrackId, VersionId};
use au_contracts::model::{
    ArtistRef, AudioFormat, Availability, Codec, ReplayGain, Track, TrackState, TrackVersion, Trim,
};
use au_contracts::provider::{RemoteTrack, StreamSource};
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_engine::handlers::playback::{self, Saved};
use au_engine::spine::{EngineCx, Event, Filled, Library, Modules, Part};
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_testkit::{AudioCall, FakeAudio, FakeFiles, FakePlatform, FakeProvider, FakeRuntime, library};

/// Every song is this long, unless a test changes it.
pub const LENGTH_MS: u32 = 200_000;
/// Nothing was asked, told or said.
pub const NOTHING: [&str; 0] = [];

// ---- songs --------------------------------------------------------------------------------------------------

/// `Song 7`, with one file at the first server.
pub fn song(id: i64) -> Track {
    let artist = |id, name: &str| ArtistRef {
        id: ArtistId(id),
        name: name.into(),
    };
    Track {
        id: TrackId(id),
        title: format!("Song {id}"),
        artists: vec![artist(1, "Nova Kei"), artist(2, "Mira")],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: LENGTH_MS,
        cover: None,
        versions: vec![version(id, 1)],
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

/// The file of a song at this server. The first one has the better files.
pub fn version(song: i64, server: i64) -> TrackVersion {
    let (codec, bitrate_kbps) = if server == 1 {
        (Codec::Flac, 900)
    } else {
        (Codec::Mp3, 320)
    };
    TrackVersion {
        id: VersionId(song * 10 + server),
        source: SourceId(server),
        item: file(song, server),
        title: format!("Song {song}"),
        album: None,
        format: AudioFormat {
            codec,
            sample_rate_hz: Some(44_100),
            bit_depth: None,
            channels: Some(2),
            bitrate_kbps: Some(bitrate_kbps),
        },
        size_bytes: None,
        availability: Availability::Online,
        gain: ReplayGain::default(),
    }
}

fn file(song: i64, server: i64) -> String {
    format!("{song}{}", if server == 1 { 'a' } else { 'b' })
}

pub fn tracks(songs: impl IntoIterator<Item = i64>) -> PlayTarget {
    PlayTarget::Tracks(songs.into_iter().map(TrackId).collect())
}

/// A server with a file of every song. It thinks for so long about every question.
fn server(number: i64, songs: i64, rt: &Arc<FakeRuntime>, needs_ms: u64) -> Arc<FakeProvider> {
    let like = library(1, 1).remove(0);
    let row = |song| {
        let item = file(song, number);
        RemoteTrack {
            path: Some(format!("/music/{item}")),
            item,
            ..like.clone()
        }
    };
    let server = FakeProvider::with((1..=songs).map(row).collect());
    Arc::new(server.id(SourceId(number)).latency(rt.clone(), needs_ms))
}

// ---- the other modules --------------------------------------------------------------------------------------

/// The library, and what other modules answer when the player asks them.
pub struct Shelf {
    rt: Arc<FakeRuntime>,
    songs: Mutex<BTreeMap<TrackId, Track>>,
    /// It takes so long to find the songs of a target.
    needs_ms: Mutex<u64>,
    more: Mutex<Vec<TrackId>>,
}

impl Shelf {
    pub fn get(&self, song: TrackId) -> Option<Track> {
        self.songs.lock().unwrap().get(&song).cloned()
    }

    pub fn edit(&self, song: i64, change: impl FnOnce(&mut Track)) {
        change(self.songs.lock().unwrap().get_mut(&TrackId(song)).unwrap());
    }

    pub fn put(&self, song: Track) {
        self.songs.lock().unwrap().insert(song.id, song);
    }

    pub fn remove(&self, song: i64) {
        self.songs.lock().unwrap().remove(&TrackId(song));
    }

    pub fn needs(&self, ms: u64) {
        *self.needs_ms.lock().unwrap() = ms;
    }

    /// The music goes on with these when the queue runs out.
    pub fn goes_on_with(&self, songs: impl IntoIterator<Item = i64>) {
        *self.more.lock().unwrap() = songs.into_iter().map(TrackId).collect();
    }
}

fn entry(song: &Track) -> QueueEntry {
    QueueEntry {
        track: song.id,
        album: None,
        artist: song.artists.first().map(|artist| artist.id),
        duration_ms: song.duration_ms,
        origin: ItemOrigin::Context,
        rating: None,
        last_played_at: None,
    }
}

impl Library for Shelf {
    fn expand(&self, what: &PlayTarget) -> BoxFut<'_, Result<Vec<QueueEntry>, CoreError>> {
        let songs = self.songs.lock().unwrap();
        let list = match what {
            PlayTarget::Tracks(ids) => Ok(ids.iter().filter_map(|id| songs.get(id)).map(entry).collect()),
            // By title: 1, 10, 11, 2, 3.
            PlayTarget::List { .. } => {
                let mut all: Vec<&Track> = songs.values().collect();
                all.sort_by_cached_key(|song| song.title.clone());
                Ok(all.into_iter().map(entry).collect())
            }
            PlayTarget::Liked => Ok(Vec::new()),
            _ => Err(CoreError::new(ErrorCode::NotFound, "no songs under this name")),
        };
        let needs_ms = *self.needs_ms.lock().unwrap();
        Box::pin(async move {
            if needs_ms > 0 {
                self.rt.sleep_ms(needs_ms).await;
            }
            list
        })
    }

    fn track(&self, id: TrackId) -> BoxFut<'_, Result<Track, CoreError>> {
        let missing = || CoreError::new(ErrorCode::NotFound, "no such song");
        Box::pin(ready(self.get(id).ok_or_else(missing)))
    }
}

/// Only the player is real.
struct Around {
    shelf: Arc<Shelf>,
    told: Arc<Mutex<Vec<Event>>>,
    saved: Arc<Mutex<Option<Saved>>>,
}

impl Modules for Around {
    fn start(&self, cx: &EngineCx) -> Option<TaskHandle> {
        match cx.part() {
            Part::System | Part::Queue | Part::Playback => Filled.start(cx),
            // It stands for everybody who listens, and stops after the player.
            Part::Scrobble => {
                let (mut events, told) = (cx.listen(), self.told.clone());
                Some(cx.spawn(async move {
                    while let Some(event) = events.recv().await {
                        told.lock().unwrap().push(event);
                    }
                }))
            }
            // It stops after the player as well, and then writes down where that was.
            Part::Session => {
                let (own, saved) = (cx.clone(), self.saved.clone());
                Some(cx.spawn(async move {
                    own.stopping().await;
                    *saved.lock().unwrap() = Some(playback::saved(&own));
                }))
            }
            _ => None,
        }
    }

    fn library(&self, _: &EngineCx) -> Arc<dyn Library> {
        self.shelf.clone()
    }

    fn plan<'a>(&'a self, _: &'a EngineCx, _: &'a Track, _: &'a Track) -> BoxFut<'a, Option<MixPlan>> {
        Box::pin(ready(None))
    }

    fn local<'a>(&'a self, _: &'a EngineCx, _: VersionId) -> BoxFut<'a, Option<StreamSource>> {
        Box::pin(ready(None))
    }

    fn more<'a>(&'a self, _: &'a EngineCx, _: &'a [TrackId]) -> BoxFut<'a, Vec<TrackId>> {
        Box::pin(ready(self.shelf.more.lock().unwrap().clone()))
    }
}

// ---- the world ----------------------------------------------------------------------------------------------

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
        let shelf = Arc::new(Shelf {
            rt: rt.clone(),
            songs: Mutex::new((1..=songs).map(|id| (TrackId(id), song(id))).collect()),
            needs_ms: Mutex::default(),
            more: Mutex::default(),
        });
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
        self.events().iter().map(event_in_short).collect()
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
        assert_eq!(world.asked(), ["dsp"], "the backend gets to know the volume before it plays anything");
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

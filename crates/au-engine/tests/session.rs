//! The session survives restarts: the queue, the song, where it was, and how it sounded.
#![cfg(test)]

use std::collections::BTreeMap;
use std::future::ready;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use au_contracts::audio::{EqCurve, GainMode, MixPlan};
use au_contracts::engine::{
    EngineApi, Intent, ItemOrigin, PlayStatus, PlayTarget, PlaybackIntent, PlaybackSlice, QueueEntry, QueueIntent,
    QueueSlice, RepeatMode, ShuffleMode, Start,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{ArtistId, QueueId, SourceId, TrackId, VersionId};
use au_contracts::model::{
    ArtistRef, AudioFormat, Availability, Codec, ReplayGain, Track, TrackState, TrackVersion, Trim,
};
use au_contracts::provider::{RemoteTrack, StreamSource};
use au_contracts::rt::{BoxFut, Runtime};
use au_engine::spine::{EngineCx, Library, Modules, Part};
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::queues::{LoadedQueue, QueueItems, QueueRepo, QueueSlot};
use au_testkit::{AudioCall, FakeAudio, FakeFiles, FakePlatform, FakeProvider, FakeRuntime, library};

/// Every song is this long.
const LENGTH_MS: u32 = 200_000;

// ---- songs --------------------------------------------------------------------------------------------------

fn song(id: i64) -> Track {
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
        versions: vec![version(id)],
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn version(song: i64) -> TrackVersion {
    TrackVersion {
        id: VersionId(song * 10 + 1),
        source: SourceId(1),
        item: format!("{song}a"),
        title: format!("Song {song}"),
        album: None,
        format: AudioFormat {
            codec: Codec::Flac,
            sample_rate_hz: Some(44_100),
            bit_depth: None,
            channels: Some(2),
            bitrate_kbps: Some(900),
        },
        size_bytes: None,
        availability: Availability::Online,
        gain: ReplayGain::default(),
    }
}

fn tracks(songs: impl IntoIterator<Item = i64>) -> PlayTarget {
    PlayTarget::Tracks(songs.into_iter().map(TrackId).collect())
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

fn slot(ordinal: u32, song: i64) -> QueueSlot {
    QueueSlot {
        ordinal,
        entry: QueueEntry {
            track: TrackId(song),
            album: None,
            artist: None,
            duration_ms: LENGTH_MS,
            origin: ItemOrigin::Context,
            rating: None,
            last_played_at: None,
        },
    }
}

// ---- the library, and the database around it ----------------------------------------------------------------

struct Shelf {
    rt: Arc<FakeRuntime>,
    songs: Mutex<BTreeMap<TrackId, Track>>,
    needs_ms: Mutex<u64>,
}

impl Shelf {
    fn new(rt: &Arc<FakeRuntime>, songs: i64) -> Arc<Self> {
        Arc::new(Self {
            rt: rt.clone(),
            songs: Mutex::new((1..=songs).map(|id| (TrackId(id), song(id))).collect()),
            needs_ms: Mutex::default(),
        })
    }

    fn ids(&self) -> Vec<i64> {
        self.songs.lock().unwrap().keys().map(|id| id.0).collect()
    }

    fn remove(&self, song: i64) {
        self.songs.lock().unwrap().remove(&TrackId(song));
    }

    fn needs(&self, ms: u64) {
        *self.needs_ms.lock().unwrap() = ms;
    }
}

impl Library for Shelf {
    fn expand(&self, what: &PlayTarget) -> BoxFut<'_, Result<Vec<QueueEntry>, CoreError>> {
        let list = {
            let songs = self.songs.lock().unwrap();
            match what {
                PlayTarget::Tracks(ids) => Ok(ids.iter().filter_map(|id| songs.get(id)).map(entry).collect()),
                PlayTarget::Liked => Ok(Vec::new()),
                _ => Err(CoreError::new(ErrorCode::NotFound, "no songs under this name")),
            }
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
        let song = self.songs.lock().unwrap().get(&id).cloned();
        let needs_ms = *self.needs_ms.lock().unwrap();
        Box::pin(async move {
            if needs_ms > 0 {
                self.rt.sleep_ms(needs_ms).await;
            }
            song.ok_or_else(|| CoreError::new(ErrorCode::NotFound, "no such song"))
        })
    }
}

struct Around {
    shelf: Arc<Shelf>,
}

impl Modules for Around {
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
        Box::pin(ready(Vec::new()))
    }
}

fn open_db(rt: &Arc<FakeRuntime>) -> Db {
    let config = DbConfig {
        location: DbLocation::Memory,
        readers: 1,
    };
    rt.block_on(Db::open(config, rt.clone())).unwrap()
}

fn seed_tracks(rt: &Arc<FakeRuntime>, db: &Db, songs: i64) {
    if songs == 0 {
        return;
    }
    let mut sql = String::new();
    for id in 1..=songs {
        sql.push_str(&format!(
            "INSERT INTO tracks(title, sort_title, duration_ms, match_key, added_at) \
             VALUES ('Song {id}', 'Song {id}', {LENGTH_MS}, 'key{id}', 0);"
        ));
    }
    rt.block_on(db.write("seed session tracks", move |tx| {
        tx.execute_batch(&sql)?;
        Ok(())
    }))
    .unwrap();
}

fn delete_track(rt: &Arc<FakeRuntime>, db: &Db, song: i64) {
    let sql = format!("DELETE FROM tracks WHERE id = {song};");
    rt.block_on(db.write("delete a session track", move |tx| {
        tx.execute_batch(&sql)?;
        Ok(())
    }))
    .unwrap();
}

fn build_engine(rt: Arc<FakeRuntime>, db: Db, shelf: Arc<Shelf>, audio: Arc<FakeAudio>) -> Engine {
    let builder = EngineBuilder {
        rt: rt.clone(),
        platform: FakePlatform::new(),
        files: FakeFiles::new(),
        db: Some(db.clone()),
        net: None,
        audio: audio.clone(),
        factories: ProviderFactories::new(),
        hooks: Hooks::default(),
    };
    let engine = builder.build_with(Around { shelf: shelf.clone() });
    let base = library(1, 1).remove(0);
    let rows: Vec<RemoteTrack> = shelf
        .ids()
        .into_iter()
        .map(|id| RemoteTrack {
            item: format!("{id}a"),
            title: format!("Song {id}"),
            duration_ms: LENGTH_MS,
            path: Some(format!("/music/{id}a")),
            ..base.clone()
        })
        .collect();
    engine
        .cx(Part::Playback)
        .providers
        .put(Arc::new(FakeProvider::with(rows)));
    engine
}

// ---- a running engine and its surroundings ------------------------------------------------------------------

struct World {
    rt: Arc<FakeRuntime>,
    db: Db,
    audio: Arc<FakeAudio>,
    shelf: Arc<Shelf>,
    engine: Engine,
}

impl World {
    fn empty() -> Self {
        let rt = FakeRuntime::new();
        let db = open_db(&rt);
        let shelf = Shelf::new(&rt, 0);
        Self::from_parts(rt, db, shelf)
    }

    fn new(songs: i64) -> Self {
        let rt = FakeRuntime::new();
        let db = open_db(&rt);
        seed_tracks(&rt, &db, songs);
        let shelf = Shelf::new(&rt, songs);
        Self::from_parts(rt, db, shelf)
    }

    fn from_parts(rt: Arc<FakeRuntime>, db: Db, shelf: Arc<Shelf>) -> Self {
        let audio = FakeAudio::new(rt.clone());
        let engine = build_engine(rt.clone(), db.clone(), shelf.clone(), audio.clone());
        Self {
            rt,
            db,
            audio,
            shelf,
            engine,
        }
    }

    fn ready(&self) {
        self.rt.block_on(self.engine.ready());
    }

    fn rest(&self) {
        self.rt.run_until_idle();
    }

    fn wait(&self, ms: u64) {
        self.rt.advance_ms(ms);
    }

    fn press(&self, intent: PlaybackIntent) {
        self.engine.dispatch(Intent::Playback(intent));
        self.rest();
    }

    fn change(&self, intent: QueueIntent) {
        self.engine.dispatch(Intent::Queue(intent));
        self.rest();
    }

    fn play(&self, songs: impl IntoIterator<Item = i64>) {
        self.change(QueueIntent::Play {
            what: tracks(songs),
            start: Start::First,
            shuffle: None,
        });
    }

    fn seek(&self, ms: u32) {
        let play = self.now().play;
        self.press(PlaybackIntent::SeekTo { ms, play, sequence: 0 });
    }

    fn now(&self) -> Arc<PlaybackSlice> {
        self.engine.slices().playback.borrow().clone()
    }

    fn queue(&self) -> Arc<QueueSlice> {
        self.engine.slices().queue.borrow().clone()
    }

    fn position(&self) -> u32 {
        self.now().position_at(self.rt.mono_ms())
    }

    fn stored(&self) -> LoadedQueue {
        let mut all = self.rt.block_on(QueueRepo::new(self.db.clone()).load_all()).unwrap();
        let active = all.iter().find(|queue| queue.active).cloned();
        active.unwrap_or_else(|| all.pop().unwrap())
    }

    fn restart(self) -> Self {
        let World {
            rt, db, shelf, engine, ..
        } = self;
        rt.block_on(engine.shutdown());
        drop(engine);
        let audio = FakeAudio::new(rt.clone());
        let engine = build_engine(rt.clone(), db.clone(), shelf.clone(), audio.clone());
        Self {
            rt,
            db,
            audio,
            shelf,
            engine,
        }
    }

    fn crash(self) -> Self {
        let World {
            rt, db, shelf, engine, ..
        } = self;
        drop(engine);
        let audio = FakeAudio::new(rt.clone());
        let engine = build_engine(rt.clone(), db.clone(), shelf.clone(), audio.clone());
        Self {
            rt,
            db,
            audio,
            shelf,
            engine,
        }
    }
}

fn at_once<T>(mut future: BoxFut<'static, T>) -> Option<T> {
    match future.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => Some(value),
        Poll::Pending => None,
    }
}

// ---- the tests ----------------------------------------------------------------------------------------------

#[test]
fn restores_queue_position_and_modes() {
    let world = World::new(6);
    world.ready();
    world.press(PlaybackIntent::SetVolume { value: 0.35 });
    let mut eq = EqCurve::flat();
    eq.bands[0].gain_db = 3.5;
    world.press(PlaybackIntent::SetEq { curve: Some(eq) });
    world.press(PlaybackIntent::SetCrossfade { ms: 4_000 });
    world.press(PlaybackIntent::SetGainMode { mode: GainMode::Album });
    world.press(PlaybackIntent::SetMuted { on: true });
    world.press(PlaybackIntent::SetBalance { value: -0.25 });
    world.press(PlaybackIntent::SetMono { on: true });
    world.press(PlaybackIntent::SetSkipSilence { on: true });
    world.press(PlaybackIntent::SetCrossfadeOnSkip { on: true });
    world.press(PlaybackIntent::SetFadeOnPause { on: false });
    world.press(PlaybackIntent::SetPitch { semitones: 2.5 });
    world.change(QueueIntent::Play {
        what: tracks(1..=6),
        start: Start::Place { index: 2 },
        shuffle: Some(ShuffleMode::Tracks),
    });
    world.change(QueueIntent::SetRepeat { mode: RepeatMode::All });
    assert_eq!(world.now().track.as_ref().map(|track| track.id), Some(TrackId(3)));
    world.wait(42_000);
    world.press(PlaybackIntent::Pause);
    world.wait(5_000);
    assert_eq!(world.stored().position_ms, 42_000);

    let expected_dsp = world.now().dsp.clone();
    let expected_position = world.position();
    let old_queue = world.queue();
    let world = world.restart();
    world.ready();
    world.rest();

    assert_eq!(world.now().status, PlayStatus::Playing);
    assert_eq!(world.now().dsp, expected_dsp);
    assert!(
        world.position().abs_diff(expected_position) <= 2_000,
        "restored at {} instead of {expected_position}",
        world.position()
    );
    assert_eq!(world.now().track.as_ref().map(|track| track.id), Some(TrackId(3)));
    let new_queue = world.queue();
    assert_eq!(new_queue.active, old_queue.active);
    assert_eq!(new_queue.count, old_queue.count);
    assert_eq!(new_queue.shuffle, ShuffleMode::Tracks);
    assert_eq!(new_queue.repeat, RepeatMode::All);
    assert_eq!(new_queue.place, old_queue.place);
    let current = |queue: &QueueSlice| {
        queue
            .current
            .as_ref()
            .map(|item| (item.ordinal, item.track, item.duration_ms))
    };
    assert_eq!(current(&new_queue), current(&old_queue));
    let next = |queue: &QueueSlice| {
        queue
            .next
            .iter()
            .map(|item| (item.ordinal, item.track, item.duration_ms))
            .collect::<Vec<_>>()
    };
    assert_eq!(next(&new_queue), next(&old_queue));
    assert!(
        world
            .audio
            .calls()
            .iter()
            .any(|call| matches!(call, AudioCall::Load { .. }))
    );
    world.wait(1_000);
    assert_eq!(world.position(), expected_position + 1_000);
}

#[test]
fn crash_loses_at_most_five_seconds() {
    let world = World::new(3);
    world.ready();
    world.play(1..=3);
    world.wait(12_000);
    let was = world.position();
    assert_eq!(was, 12_000);
    let world = world.crash();
    world.ready();
    world.rest();
    let now = world.position();
    assert_eq!(world.now().status, PlayStatus::Playing);
    assert!(was.abs_diff(now) <= 5_000, "lost {} ms", was.abs_diff(now));
    assert_eq!(world.queue().current.as_ref().map(|item| item.track), Some(TrackId(1)));
}

#[test]
fn crash_after_skip_and_seek_restores_the_right_occurrence() {
    let world = World::new(3);
    world.ready();
    world.play([1, 2, 1, 3]);
    world.wait(6_000);
    for _ in 0..2 {
        world.engine.dispatch(Intent::Playback(PlaybackIntent::Next));
    }
    world.rest();
    world.seek(73_000);
    assert_eq!(world.now().status, PlayStatus::Loading);
    assert_eq!(world.queue().current.as_ref().unwrap().ordinal, 2);

    // Drop the engine before the skip delay expires or another periodic save runs.
    let world = world.crash();
    world.ready();
    world.rest();
    let queue = world.queue();
    let current = queue.current.as_ref().unwrap();
    assert_eq!((current.ordinal, current.track), (2, TrackId(1)));
    assert_eq!(queue.next[0].track, TrackId(3));
    assert_eq!((world.now().status, world.position()), (PlayStatus::Playing, 73_000));
    world.wait(1_000);
    assert_eq!(world.position(), 74_000);
}

#[test]
fn missing_track_is_skipped() {
    let rt = FakeRuntime::new();
    let db = open_db(&rt);
    seed_tracks(&rt, &db, 3);
    let repo = QueueRepo::new(db.clone());
    rt.block_on(repo.create("Old".into(), "old".into(), 9)).unwrap();
    let queue = rt.block_on(repo.create("Queue".into(), "icon".into(), 10)).unwrap();
    assert_eq!(queue, QueueId(2));
    let items = QueueItems {
        base: vec![slot(0, 1), slot(1, 2), slot(2, 3)],
        play: vec![1, 2, 0],
        current: Some(1),
        position_ms: 5_000,
        shuffle: ShuffleMode::Off,
        repeat: RepeatMode::Off,
        seed: 0,
        speed: 1.0,
    };
    rt.block_on(repo.save_items(queue, items, 11)).unwrap();
    delete_track(&rt, &db, 2);
    let shelf = Shelf::new(&rt, 3);
    shelf.remove(2);
    let world = World::from_parts(rt, db, shelf);
    world.ready();
    let now = world.now();
    assert_eq!(now.status, PlayStatus::Paused);
    assert_eq!(now.track.as_ref().map(|track| track.id), Some(TrackId(3)));
    assert_eq!(world.position(), 0);
    let queue = world.queue();
    assert_eq!(queue.active, QueueId(2), "the queue keeps its identity");
    assert_eq!(queue.count, 2);
    assert_eq!(queue.current.as_ref().map(|item| item.track), Some(TrackId(3)));
    let next: Vec<TrackId> = queue.next.iter().map(|item| item.track).collect();
    assert_eq!(next, vec![TrackId(1)]);
}

#[test]
fn first_start_is_empty_not_an_error() {
    let world = World::empty();
    world.ready();
    let queue = world.queue();
    assert_eq!(queue.count, 0);
    assert!(queue.current.is_none());
    assert_eq!(world.now().status, PlayStatus::Idle);
    assert!(world.engine.slices().system.borrow().warnings.is_empty());
    assert!(at_once(world.engine.next_notice()).is_none(), "no notice");
    let stored = world.stored();
    assert_eq!(stored.id, QueueId(1));
    assert!(stored.active);
    assert!(stored.base.is_empty());
}

#[test]
fn position_is_saved_without_rewriting_the_queue() {
    let world = World::new(3);
    world.ready();
    world.play([1, 2, 3]);
    assert_eq!(world.stored().base.len(), 3);
    let audit = "CREATE TABLE queue_item_changes (kind TEXT NOT NULL); \
                 CREATE TRIGGER audit_qi_insert AFTER INSERT ON queue_items \
                 BEGIN INSERT INTO queue_item_changes(kind) VALUES ('insert'); END; \
                 CREATE TRIGGER audit_qi_update AFTER UPDATE ON queue_items \
                 BEGIN INSERT INTO queue_item_changes(kind) VALUES ('update'); END; \
                 CREATE TRIGGER audit_qi_delete AFTER DELETE ON queue_items \
                 BEGIN INSERT INTO queue_item_changes(kind) VALUES ('delete'); END;";
    world
        .rt
        .block_on(world.db.write("audit session queue items", move |tx| {
            tx.execute_batch(audit)?;
            Ok(())
        }))
        .unwrap();
    world.wait(12_000);
    let read = world.db.read(|conn| {
        conn.query_row("SELECT COUNT(*) FROM queue_item_changes", [], |row| {
            row.get::<_, i64>(0)
        })
    });
    let changes: i64 = world.rt.block_on(read).unwrap();
    assert_eq!(changes, 0, "position ticks must not rewrite queue_items");
    assert_eq!(world.stored().position_ms, 10_000);
}

#[test]
fn pauses_seeks_and_skips_are_saved_at_once() {
    let world = World::new(3);
    world.ready();
    world.play([1, 2, 3]);
    world.wait(3_000);
    world.press(PlaybackIntent::Pause);
    let paused = world.stored();
    assert_eq!(paused.position_ms, 3_000);
    assert_eq!(paused.current, Some(0));

    world.seek(90_000);
    assert_eq!(world.stored().position_ms, 90_000);

    world.press(PlaybackIntent::Next);
    let changed = world.stored();
    assert_eq!(changed.current, Some(1));
    assert_eq!(changed.position_ms, 0);
}

#[test]
fn delayed_library_waits_before_the_first_screen() {
    let rt = FakeRuntime::new();
    let db = open_db(&rt);
    seed_tracks(&rt, &db, 2);
    let repo = QueueRepo::new(db.clone());
    let queue = rt.block_on(repo.create("Queue".into(), "icon".into(), 10)).unwrap();
    let items = QueueItems {
        base: vec![slot(0, 1), slot(1, 2)],
        play: vec![0, 1],
        current: Some(0),
        position_ms: 4_000,
        shuffle: ShuffleMode::Off,
        repeat: RepeatMode::Off,
        seed: 0,
        speed: 1.0,
    };
    rt.block_on(repo.save_items(queue, items, 11)).unwrap();
    let shelf = Shelf::new(&rt, 2);
    shelf.needs(750);
    let world = World::from_parts(rt, db, shelf);
    world.rest();
    assert!(
        at_once(world.engine.ready()).is_none(),
        "the first screen waits for the library"
    );
    assert_eq!(world.stored().base.len(), 2, "the saved queue is not written over");

    world.rt.advance_ms(750);
    world.ready();
    let queue = world.queue();
    assert_eq!(queue.count, 2);
    assert_eq!(queue.current.as_ref().map(|item| item.track), Some(TrackId(1)));
    assert_eq!(world.position(), 4_000);
}

#[test]
fn restoring_ten_thousand_songs_is_fast() {
    let count = 10_000i64;
    let rt = FakeRuntime::new();
    let db = open_db(&rt);
    seed_tracks(&rt, &db, count);
    let repo = QueueRepo::new(db.clone());
    let id = rt.block_on(repo.create("Big".into(), "icon".into(), 10)).unwrap();
    let base: Vec<QueueSlot> = (0..count)
        .map(|index| slot(u32::try_from(index).unwrap(), index + 1))
        .collect();
    let play: Vec<u32> = (0..u32::try_from(count).unwrap()).rev().collect();
    let items = QueueItems {
        base,
        play,
        current: Some(u32::try_from(count).unwrap() - 1),
        position_ms: 42,
        shuffle: ShuffleMode::Tracks,
        repeat: RepeatMode::All,
        seed: 7,
        speed: 1.0,
    };
    rt.block_on(repo.save_items(id, items, 11)).unwrap();
    let shelf = Shelf::new(&rt, count);
    let world = World::from_parts(rt, db, shelf);
    let started = Instant::now();
    world.ready();
    let elapsed = started.elapsed();
    assert_eq!(world.queue().count, 10_000);
    assert_eq!(world.queue().current.as_ref().map(|item| item.ordinal), Some(9_999));
    assert_eq!(world.position(), 42);
    if !cfg!(debug_assertions) {
        assert!(
            elapsed < Duration::from_millis(100),
            "restoring 10 000 songs took {elapsed:?}"
        );
    }
}

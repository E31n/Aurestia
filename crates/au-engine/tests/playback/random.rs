//! 5 000 intents, events and accidents in a row, in an order that nobody would think of.
//!
//! What is impossible, whatever happens:
//!
//! - The player loads a song that is not the current one. [`Radio`] looks at the screen with every load.
//! - Something sounds and the screen shows another song or says that nothing plays, or the other way round. The backend
//!   only has one deck, so two songs at the same time are impossible anyway.
//! - What was preloaded is not one of the songs that can follow.
//! - A play begins before the one before it has ended, or it ends twice, or never.
//! - The time goes back although the user has not moved it.
//! - The two slices and the pages of the queue contradict each other. The revision goes back, or the name of an entry
//!   means another song than before.
//! - It loads forever. Once everything works again, "play" plays, and "pause" is silence.
//! - A part of the engine breaks, or there is a notice without a text.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use au_contracts::engine::{
    EngineApi, Intent, PlayStatus, PlayTarget, PlaybackIntent, Query, QueryResult, QueueIntent, QueuePage, RepeatMode,
    ShuffleMode, Start, TrackFilter, TrackSort,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{AlbumId, TrackId};
use au_contracts::provider::MediaProvider;
use au_contracts::rt::Runtime;
use au_engine::handlers::playback;
use au_engine::spine::Event;
use fastrand::Rng;

use crate::radio::Radio;
use crate::world::{World, tracks, version};

const STEPS: u32 = 5_000;
const SONGS: i64 = 12;
/// Nothing is wrong with these. Of the others, some have broken files, some are only at the slow server, and one is
/// nowhere.
const GOOD: [i64; 6] = [1, 2, 4, 7, 9, 12];

#[test]
fn nothing_impossible_in_5000_steps() {
    for seed in 1..=4 {
        Chaos::new(seed).run();
    }
}

struct Chaos {
    world: World<Radio>,
    seed: u64,
    rng: Rng,
    /// What has happened last, for whoever has to find out why.
    story: VecDeque<String>,
    before: Before,
}

/// What was true when somebody looked the last time.
#[derive(Default)]
struct Before {
    /// The play that has begun and not ended.
    open: Option<u64>,
    /// The number of the last play that has begun, and how many there were.
    newest: u64,
    began: u32,
    /// The play on the screen, and its time.
    play: u64,
    time: Option<(u64, u32)>,
    /// Until this moment the time may be anywhere, because the user has moved it.
    moved_until: u64,
    revision: u64,
    names: BTreeMap<u32, TrackId>,
}

impl Chaos {
    fn new(seed: u64) -> Self {
        let world = World::with(SONGS, [0, 40], Radio::new);
        world.audio.watch(world.engine.slices().clone());
        for id in 1..=SONGS {
            // So short that many of them come to their end.
            world.shelf.edit(id, |song| song.duration_ms = 4_000 + id as u32 * 700);
        }
        for id in [2, 3, 5, 10] {
            world.shelf.edit(id, |song| song.versions.push(version(id, 2)));
        }
        world.shelf.edit(6, |song| song.versions.clear());
        world.shelf.edit(8, |song| song.versions = vec![version(8, 2)]);
        world.servers[0].remove("10a");
        for file in ["3a", "5a", "5b", "11a"] {
            world.audio.breaks(file);
        }
        world.shelf.goes_on_with([7, 5, 2]);
        Self {
            world,
            seed,
            rng: Rng::with_seed(seed),
            story: VecDeque::new(),
            before: Before::default(),
        }
    }

    fn run(mut self) {
        for step in 1..=STEPS {
            self.act();
            // Sometimes the next thing happens before anybody has heard of this one.
            if self.rng.u32(0..4) > 0 {
                self.world.rest();
            }
            if self.rng.u32(0..4) > 0 {
                self.world.audio.tell(self.rng.usize(1..5));
            }
            self.look();
            if self.rng.u32(0..8) == 0 {
                self.compare();
            }
            if step % 500 == 0 {
                self.heal();
            }
        }
        self.end();
    }

    fn note(&mut self, what: String) {
        self.story.push_back(what);
        if self.story.len() > 40 {
            self.story.pop_front();
        }
    }

    #[track_caller]
    fn must(&self, holds: bool, what: &str) {
        if holds {
            return;
        }
        let story: Vec<&str> = self.story.iter().map(String::as_str).collect();
        panic!(
            "impossible: {what}\nseed {}, after\n{}\n{:?}\nthe backend: {:?}, then {:?}",
            self.seed,
            story.join("\n"),
            self.world.now(),
            self.world.audio.sounds(),
            self.world.audio.follows(),
        );
    }
}

// ---- what happens -------------------------------------------------------------------------------------------

impl Chaos {
    fn act(&mut self) {
        match self.rng.u32(0..100) {
            0..30 => self.press_something(),
            30..50 => self.change_the_queue(),
            50..70 => self.disturb_the_backend(),
            70..80 => self.change_something_else(),
            _ => {
                let ms = self.rng.choice([0, 10, 45, 100, 250, 400, 900, 2_500, 12_000]).unwrap();
                self.note(format!("{ms} ms pass"));
                self.pass(ms);
            }
        }
    }

    fn dispatch(&mut self, intent: Intent) {
        self.note(format!("{intent:?}"));
        self.world.engine.dispatch(intent);
    }

    fn press_something(&mut self) {
        let play = self.world.now().play;
        let sequence = self.world.engine.next_seek_sequence();
        let rng = &mut self.rng;
        let intent = match rng.u32(0..20) {
            0..3 => PlaybackIntent::Toggle,
            3..6 => PlaybackIntent::Play,
            6..8 => PlaybackIntent::Pause,
            8 => PlaybackIntent::Stop,
            9..13 => PlaybackIntent::Next,
            13..15 => PlaybackIntent::Previous,
            15..17 => PlaybackIntent::SeekTo {
                ms: rng.u32(0..15_000),
                play: play + rng.u64(0..8) / 7, // seldom one that is not there yet
                sequence,
            },
            17 => PlaybackIntent::SeekBy {
                delta_ms: rng.i32(-6_000..6_000),
            },
            18 => PlaybackIntent::SetSpeed {
                value: rng.choice([0.5, 1.0, 1.5, 2.0]).unwrap(),
            },
            _ => {
                let song = rng.i64(1..=SONGS);
                PlaybackIntent::SelectVersion {
                    track: TrackId(song),
                    version: version(song, rng.i64(1..=2)).id,
                }
            }
        };
        if matches!(
            intent,
            PlaybackIntent::Stop
                | PlaybackIntent::Previous
                | PlaybackIntent::SeekTo { .. }
                | PlaybackIntent::SeekBy { .. }
        ) {
            // It may have to wait for songs that the library still looks for.
            self.before.moved_until = self.world.rt.mono_ms() + 1_000;
        }
        self.dispatch(Intent::Playback(intent));
    }

    fn change_the_queue(&mut self) {
        let queue = self.world.queue().active;
        let intent = match self.rng.u32(0..20) {
            0..7 => QueueIntent::Play {
                what: self.some_songs(8),
                start: self.somewhere(),
                shuffle: self.some_order(),
            },
            7..9 => QueueIntent::PlayNext {
                what: self.some_songs(3),
            },
            9..12 => QueueIntent::Append {
                what: self.some_songs(3),
            },
            12..14 => QueueIntent::Remove {
                queue,
                ordinals: (0..self.rng.u32(1..3)).map(|_| self.some_name()).collect(),
            },
            14 => QueueIntent::Move {
                queue,
                ordinal: self.some_name(),
                before: self.rng.bool().then(|| self.some_name()),
            },
            15..17 => QueueIntent::JumpTo {
                queue,
                ordinal: self.some_name(),
            },
            17 => QueueIntent::SetShuffle {
                mode: self.some_order().unwrap_or_default(),
            },
            18 => {
                let modes = [RepeatMode::Off, RepeatMode::All, RepeatMode::One];
                QueueIntent::SetRepeat {
                    mode: self.rng.choice(modes).unwrap(),
                }
            }
            _ => QueueIntent::Clear { queue },
        };
        self.dispatch(Intent::Queue(intent));
    }

    /// Some of them twice. Sometimes there is nothing under this name.
    fn some_songs(&mut self, most: u32) -> PlayTarget {
        match self.rng.u32(0..20) {
            0 => PlayTarget::Liked,
            1 => PlayTarget::Album(AlbumId(1)),
            2 => PlayTarget::List {
                filter: TrackFilter::All,
                sort: TrackSort::default(),
            },
            _ => tracks((0..self.rng.u32(1..=most)).map(|_| self.rng.i64(1..=SONGS))),
        }
    }

    fn somewhere(&mut self) -> Start {
        match self.rng.u32(0..3) {
            0 => Start::First,
            1 => Start::Place {
                index: self.rng.u32(0..9),
            },
            _ => Start::Song {
                id: TrackId(self.rng.i64(1..=SONGS)),
            },
        }
    }

    fn some_order(&mut self) -> Option<ShuffleMode> {
        let orders = [None, None, Some(ShuffleMode::Off), Some(ShuffleMode::Tracks)];
        self.rng.choice(orders).unwrap()
    }

    /// Of an entry that is there, that was there, or that will come.
    fn some_name(&mut self) -> u32 {
        let newest = self.before.names.last_key_value().map_or(0, |(name, _)| *name);
        self.rng.u32(newest.saturating_sub(12)..newest + 3)
    }

    fn disturb_the_backend(&mut self) {
        let codes = [
            ErrorCode::MediaUnplayable,
            ErrorCode::Offline,
            ErrorCode::NotFound,
            ErrorCode::DeviceUnavailable,
        ];
        let code = self.rng.choice(codes).unwrap();
        let radio = self.world.audio.clone();
        match self.rng.u32(0..20) {
            0..3 => {
                self.note("the backend runs dry".into());
                radio.dry(true);
            }
            3..7 => {
                self.note("the backend has data again".into());
                radio.dry(false);
            }
            7..9 => {
                self.note(format!("the backend fails: {code:?}"));
                radio.fail(code);
            }
            9..11 => {
                self.note(format!("the backend cannot play the next song: {code:?}"));
                radio.fail_next(code);
            }
            11..13 => {
                self.note("somebody calls".into());
                radio.turn(false);
            }
            13..15 => {
                self.note("the call is over".into());
                radio.turn(true);
            }
            15 => {
                let says_so = self.rng.bool();
                self.note(format!("the output is gone, and the backend says that it pauses: {says_so}"));
                radio.lose_output(says_so);
            }
            16..18 => {
                let kind = self.rng.u32(0..6);
                self.note(format!("old news of the kind {kind}"));
                radio.old_news(kind);
            }
            _ => {
                self.note("the song is nearly over".into());
                radio.hurry();
            }
        }
    }

    fn change_something_else(&mut self) {
        let cx = self.world.cx();
        let nth = self.rng.usize(0..2);
        match self.rng.u32(0..12) {
            0..2 => {
                self.note(format!("server {nth} is gone"));
                self.world.servers[nth].go_offline(true);
            }
            2..5 => {
                self.note("all servers are there".into());
                self.world.servers.iter().for_each(|server| server.go_offline(false));
            }
            5 => {
                self.note(format!("server {nth} will be too slow once"));
                let error = CoreError::new(ErrorCode::Timeout, "nobody has answered");
                self.world.servers[nth].fail_next(error);
            }
            6..8 => {
                let song = self.rng.i64(1..=SONGS);
                self.note(format!("somebody likes song {song}, or not any more"));
                self.world.shelf.edit(song, |song| song.state.liked = !song.state.liked);
                cx.slices.library.update(|library| library.revision += 1);
            }
            8 => {
                let ms = self.rng.choice([0, 0, 300]).unwrap();
                self.note(format!("the library needs {ms} ms"));
                self.world.shelf.needs(ms);
            }
            9 => {
                self.note("stop after this song, or not".into());
                let turn = |slice: &mut au_contracts::engine::PlaybackSlice| {
                    slice.stop_after_current = !slice.stop_after_current;
                };
                cx.slices.playback.update(turn);
                playback::look_again(&cx);
            }
            10 => {
                self.note("something else may come next".into());
                playback::look_again(&cx);
            }
            _ => {
                self.note("the user reads the notices".into());
                self.world.notices();
            }
        }
    }

    /// In small steps, so that the backend tells about four times a second where it is. Before any time passes, everybody
    /// knows everything: a real backend is slow, but not for half a second.
    fn pass(&mut self, ms: u64) {
        let mut left = ms;
        loop {
            self.calm_down();
            let part = left.min(250);
            self.world.wait(part);
            self.world.audio.tick();
            self.look();
            left -= part;
            if left == 0 {
                return;
            }
        }
    }

    /// Until the engine and the backend know everything about each other. No time passes.
    fn calm_down(&mut self) {
        self.world.rest();
        let mut rounds = 0;
        while self.world.audio.tell(usize::MAX) {
            self.world.rest();
            rounds += 1;
            self.must(rounds < 1_000, "the player and the backend never come to rest");
        }
    }
}

// ---- what has to be true ------------------------------------------------------------------------------------

impl Chaos {
    /// At every moment.
    fn look(&mut self) {
        let warnings = self.world.engine.slices().system.borrow().warnings.len();
        self.must(warnings == 0, "a part broke. What it said is further up");
        for event in self.world.events() {
            self.hear(event);
        }
        let (now, mono_ms) = (self.world.now(), self.world.rt.mono_ms());
        self.must(now.play >= self.before.play, "an old play is back");
        self.before.play = now.play;

        let is_free = matches!(now.status, PlayStatus::Idle | PlayStatus::Failed) || mono_ms < self.before.moved_until;
        let time = (!is_free).then(|| (now.play, now.position_at(mono_ms)));
        if let (Some((old, was)), Some((play, is))) = (self.before.time, time)
            && old == play
        {
            self.must(is >= was, "the time goes back");
        }
        self.before.time = time;
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::PlayStarted { play, .. } => {
                self.must(self.before.open.is_none(), "it begins before the last one has ended");
                self.must(play > self.before.newest, "two plays have the same number");
                self.before.open = Some(play);
                self.before.newest = play;
                self.before.began += 1;
            }
            Event::PlayEnded { play, .. } => {
                self.must(self.before.open == Some(play), "it ends without having begun, or twice");
                self.before.open = None;
            }
            _ => {}
        }
    }

    /// When everybody knows everything.
    fn compare(&mut self) {
        self.calm_down();
        self.look();
        let (now, queue) = (self.world.now(), self.world.queue());
        let shown = now.track.as_ref().map(|track| track.id);
        match self.world.audio.sounds() {
            None => self.must(now.status != PlayStatus::Playing, "the screen says that it plays"),
            Some(sound) => {
                let status = if sound.dry {
                    PlayStatus::Buffering
                } else {
                    PlayStatus::Playing
                };
                let fits = now.status == status && shown == Some(sound.song);
                self.must(fits, "the screen does not show what sounds");
            }
        }
        let current = queue.current.as_ref().map(|item| item.track);
        self.must(shown == current, "the slices show two songs");
        let known = shown.and_then(|song| self.world.shelf.get(song));
        self.must(now.track == known, "the screen shows something old about the song");

        let page = self.page();
        let place = queue.place.map(|place| place as usize);
        let behind = &page.items[place.map_or(0, |place| place + 1)..];
        let is_same = page.revision == queue.revision
            && page.total == queue.count
            && place.and_then(|place| page.items.get(place)) == queue.current.as_ref()
            && behind.iter().take(50).eq(&queue.next);
        self.must(is_same, "the pages show another queue than the slice");
        self.must(queue.revision >= self.before.revision, "the revision goes back");
        self.before.revision = queue.revision;

        let names: BTreeSet<u32> = page.items.iter().map(|item| item.ordinal).collect();
        self.must(names.len() == page.items.len(), "two entries have the same name");
        for item in &page.items {
            let first = *self.before.names.entry(item.ordinal).or_insert(item.track);
            self.must(first == item.track, "a name means another song than before");
        }

        if let Some(next) = self.world.audio.follows() {
            let can_follow = match queue.repeat {
                RepeatMode::One => current == Some(next),
                RepeatMode::All => page.items.iter().any(|item| item.track == next),
                _ => behind.iter().any(|item| item.track == next),
            };
            self.must(can_follow, "a song was prepared that does not follow");
        }
    }

    fn page(&self) -> QueuePage {
        let query = Query::Queue {
            queue: None,
            offset: 0,
            limit: 500,
        };
        match self.world.rt.block_on(self.world.engine.query(query)) {
            Ok(QueryResult::Queue(page)) => page,
            other => panic!("{other:?}"),
        }
    }

    /// Everything works again. Then nothing loads forever, and the buttons do what they say.
    fn heal(&mut self) {
        self.note("everything works again".into());
        self.calm_down();
        for server in &self.world.servers {
            server.go_offline(false);
            // An error that nobody has met yet still lies in wait.
            let _ = self.world.rt.block_on(server.health());
        }
        self.world.shelf.needs(0);
        self.world.audio.dry(false);
        self.world.notices();
        let cx = self.world.cx();
        cx.slices.playback.update(|slice| slice.stop_after_current = false);
        playback::look_again(&cx);
        let mut tries = 0;
        loop {
            self.pass(500);
            self.compare();
            if !matches!(self.world.now().status, PlayStatus::Loading | PlayStatus::Buffering) {
                break;
            }
            tries += 1;
            self.must(tries < 40, "it loads forever");
        }

        self.dispatch(Intent::Queue(QueueIntent::SetRepeat { mode: RepeatMode::Off }));
        self.dispatch(Intent::Queue(QueueIntent::Play {
            what: tracks(GOOD),
            start: Start::First,
            shuffle: Some(ShuffleMode::Off),
        }));
        self.pass(500);
        self.compare();
        let stands = |world: &World<Radio>| (world.stands().0, world.stands().1);
        let plays = (PlayStatus::Playing, GOOD[0]);
        self.must(stands(&self.world) == plays, "somebody has pressed play, and it does not play");
        let next = Some(TrackId(GOOD[1]));
        self.must(self.world.audio.follows() == next, "the next song is not ready");

        self.dispatch(Intent::Playback(PlaybackIntent::Pause));
        self.compare();
        self.must(self.world.audio.sounds().is_none(), "a pause is no silence");
        self.dispatch(Intent::Playback(PlaybackIntent::Play));
        self.compare();
        self.must(stands(&self.world) == plays, "it does not go on after a pause");
    }

    fn end(mut self) {
        self.note("the app is closed".into());
        self.calm_down();
        let saved = self.world.close();
        self.look();
        self.must(self.before.open.is_none(), "a play has never ended");
        self.must(self.world.audio.sounds().is_none(), "the music plays on without the app");
        let count = self.world.queue().count as usize;
        self.must(saved.entries.len() == count, "not everything was saved");
        self.must(self.before.began > 50, "that was too quiet to prove anything");
    }
}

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

mod accidents;
mod checks;

use std::collections::{BTreeMap, VecDeque};

use au_contracts::engine::{
    EngineApi, Intent, PlayStatus, PlaybackIntent, QueueIntent, RepeatMode, ShuffleMode, Start,
};
use au_contracts::ids::TrackId;
use au_contracts::provider::MediaProvider;
use au_engine::handlers::playback;
use fastrand::Rng;

use crate::radio::Radio;
use crate::shelf::{tracks, version};
use crate::world::World;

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

// ---- from step to step --------------------------------------------------------------------------------------

impl Chaos {
    /// In small steps, so that the backend tells about four times a second where it is. Before any time passes,
    /// everybody knows everything: a real backend is slow, but not for half a second.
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
        self.must(
            stands(&self.world) == plays,
            "somebody has pressed play, and it does not play",
        );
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
        self.must(
            self.world.audio.sounds().is_none(),
            "the music plays on without the app",
        );
        let count = self.world.queue().count as usize;
        self.must(saved.entries.len() == count, "not everything was saved");
        self.must(self.before.began > 50, "that was too quiet to prove anything");
    }
}

//! The player: what plays, what comes after it, and what the screens see of both.
//!
//! All of it is plain data without a clock, a task or a lock. [`Player::step`] takes in one thing that has happened.
//! Once everything that has happened is in, [`Player::settle`] draws the conclusions: so of 20 skips in a row only the
//! last one looks for its song. What has to be done for it comes out as a list of effects, and whoever has asked for
//! something hears the answer as one more thing that has happened. The task in `desk` keeps this going.
//!
//! Two things tell where it stands:
//!
//! - [`Wish`], what the user wants: play, pause or stop.
//! - [`Stage`], how far the current song is: nobody has begun yet, somebody looks for it, it is loaded, cut off from
//!   its source, or cannot be played.
//!
//! What the backend does by itself, for example during a phone call, changes the wish. So the two never argue for long:
//! at the end of every turn, whatever is loaded gets to know what is wanted.

mod ahead;
mod clock;
mod events;
mod intents;
mod line;
mod play;
mod show;
mod sound;
mod stage;
mod trouble;

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use au_contracts::audio::{OutputDevice, PlayToken};
use au_contracts::engine::{PlayStatus, ShuffleRules};
use au_contracts::ids::{TrackId, UnixMs, VersionId};
use au_contracts::model::AudioFormat;

use self::ahead::{Ahead, Next};
use self::clock::Clock;
use self::line::Waiting;
use self::sound::Sound;
use self::stage::{Over, Play, Stage, Wish};
use super::find::{Found, Lost};
use super::message::{Answer, Done, Effect, Input, Question};
use super::saved::Saved;
use crate::handlers::queue::entries::{Entries, Page};
use crate::handlers::queue::songs::Songs;
use crate::handlers::sound::Profiles;

/// What the player has to know from outside. It is the same during one turn.
#[derive(Clone, Copy, Default)]
pub struct Around {
    pub mono_ms: u64,
    pub unix_ms: UnixMs,
    pub shuffle_rules: ShuffleRules,
    /// A part of the song is repeated, so its time goes back by itself.
    pub loops: bool,
    pub until: Until,
}

/// Where the music shall end. `practice` says so in the playback slice.
#[derive(Clone, Copy, Default)]
pub struct Until {
    /// After the current song.
    pub this_song: bool,
    /// After the last one in the queue, also when more would go on.
    pub this_queue: bool,
}

/// What the backend got under a token.
struct Loaded {
    token: PlayToken,
    track: TrackId,
    format: AudioFormat,
    /// `None`: a server has made it smaller.
    original: Option<VersionId>,
    substitute: bool,
    /// The library does not know how long this version is.
    unmeasured: Option<VersionId>,
    measuring: Option<u64>,
    /// Server estimate for display only, scoped to the backend load.
    hint_ms: Option<u32>,
}

#[derive(Default)]
pub struct Player {
    pub around: Around,
    entries: Entries,
    songs: Songs,
    /// Of the current entry. `None`: the queue has none.
    play: Option<Play>,
    wish: Wish,
    clock: Clock,
    ahead: Ahead,
    line: VecDeque<Waiting>,
    sound: Sound,
    profiles: Arc<Profiles>,
    /// What the backend has loaded, as far as it was told.
    deck: Option<PlayToken>,
    /// Keep the old deck until its pause fade has finished.
    parking: bool,
    /// Songs in a row that nobody could play.
    failures: u32,
    /// Versions that the user has chosen, until the app is closed.
    picked: BTreeMap<TrackId, VersionId>,
    skipped_at: Option<u64>,
    /// The current song is not loaded before this moment.
    not_before: u64,
    seek_sequence: u64,
    last_play: u64,
    last_token: u64,
    last_job: u64,
    /// The last loads, the newest first.
    loads: VecDeque<Loaded>,
    /// Waits until the screens show what was brought back.
    brought_back: Option<Done>,
    /// What the queue slice was made of: the versions of the entries and of the songs.
    shown: Option<(u64, u64)>,
    last_status: PlayStatus,
    out: Vec<Effect>,
}

impl Player {
    pub fn update_around(&mut self, around: Around) {
        if self.around.shuffle_rules != around.shuffle_rules {
            self.entries.set_rules(around.shuffle_rules, around.unix_ms);
        }
        self.around = around;
    }

    /// Before anything else.
    pub fn open(&mut self, outputs: Vec<OutputDevice>, profiles: Arc<Profiles>) {
        self.profiles = profiles;
        self.sound.outputs = outputs;
        let mut dsp = self.sound.dsp.clone();
        self.profiles.apply(self.sound.output(), &mut dsp);
        self.sound.dsp = dsp;
        self.out.push(Effect::Dsp(self.sound.dsp.clone()));
    }

    pub fn step(&mut self, input: Input) {
        match input {
            Input::Playback(intent) => self.playback(intent),
            Input::Queue(intent) => self.queue(intent),
            Input::Park(done) => self.in_turn(line::Step::Park(done), None),
            Input::Audio(event) => self.audio(event),
            Input::Answer { job, answer } => self.answer(job, answer),
            Input::Song(song) => self.songs.put(*song),
            Input::Alarm => self.ring(),
            Input::LibraryChanged => self.songs.outdated(),
            Input::Reidentified { from, to, split } => self.reidentify(from, &to, split),
            Input::LookAgain => {
                self.drop_ahead();
                self.ahead.forget_song();
            }
            Input::RefreshSound => self.apply_profile(),
            Input::Restored { play, ms, plays } => {
                // A user action during startup takes precedence over the saved session.
                if self.last_play == play
                    && self.wish == Wish::Pause
                    && matches!(self.stage(), Some(Stage::Resting))
                    && self.clock.ms == ms
                    && self.line.is_empty()
                    && !self.parking
                {
                    if plays {
                        self.wish = Wish::Play;
                    } else {
                        // Without a wish to play, a failure leaves the song as it was and says nothing.
                        self.find();
                    }
                }
            }
            Input::BringBack { mut saved, plays, done } => {
                self.profiles.apply(self.sound.output(), &mut saved.dsp);
                self.bring_back(*saved, plays, done);
            }
        }
    }

    /// Nobody has anything new to tell. Now it counts what all of it means.
    pub fn settle(&mut self) {
        self.run_out();
        self.begin();
        if !self.parking {
            self.clear_deck();
        }
        self.obey();
        self.look_ahead();
        self.read_songs();
    }

    /// The app is closed. The current song stays where it is, for the next time.
    pub fn close(&mut self) {
        self.end_play(Over::Stopped);
        if self.wish == Wish::Play {
            self.wish = Wish::Pause;
        }
    }

    /// At the end of every turn: the time goes on for exactly as long as something plays.
    pub fn keep_time(&mut self) {
        let status = self.status();
        self.clock.run(status == PlayStatus::Playing, self.around.mono_ms);
        if status != self.last_status {
            tracing::debug!(play = self.last_play, from = ?self.last_status, to = ?status, "the screens");
            self.last_status = status;
        }
    }

    /// Use the actual preload, including skipped entries, shuffle and repeat.
    pub fn cache_slots(&self) -> Option<au_audio::bytes::CacheWindow> {
        let slot = |token, found: &Found| au_audio::bytes::CacheSlot {
            token,
            version: found.version.id,
            original: !found.transcoded,
        };
        let current = self.load()?;
        let next = match &self.ahead.next {
            Next::Ready(ready) => ready.token.map(|token| slot(token, &ready.found)),
            _ => None,
        };
        Some(au_audio::bytes::CacheWindow {
            current: slot(current.token, &current.found),
            next,
            resolving: !current.open || matches!(self.ahead.next, Next::Finding { .. }),
        })
    }

    /// What has to be done now, in this order.
    pub fn effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.out)
    }

    /// Everything that has to be there again after the app was closed.
    pub fn saved(&self, mono_ms: u64) -> Saved {
        Saved {
            queue: self.entries.id(),
            entries: self.entries.slots(),
            play_order: self.entries.play_order(),
            current: self.entries.current().map(|(entry, _)| entry),
            position_ms: self.clock.at(mono_ms),
            shuffle: self.entries.shuffle(),
            repeat: self.entries.repeat(),
            dsp: self.sound.dsp.clone(),
        }
    }

    pub fn page(&self, offset: u32, limit: u32) -> Page {
        self.entries.page(offset, limit)
    }

    // ---- questions and their answers

    /// The answer comes with this number.
    fn ask(&mut self, question: Question) -> u64 {
        self.last_job += 1;
        let job = self.last_job;
        self.out.push(Effect::Ask { job, question });
        job
    }

    fn answer(&mut self, job: u64, answer: Answer) {
        match answer {
            Answer::Found(found) => self.found(job, found),
            Answer::Measured(token, duration) => self.measured(job, token, duration),
            Answer::Expanded(list) => self.expanded(job, list),
            Answer::More(list) => self.more(job, list),
            Answer::Songs { round, songs } => self.songs.have_read(round, songs),
            Answer::Health(is_back) => self.checked(job, is_back),
        }
    }

    /// Something that can be played: for the current song, for the one after it, or for nobody any more.
    fn found(&mut self, job: u64, found: Result<Box<Found>, Lost>) {
        if matches!(self.stage(), Some(Stage::Finding { job: asked }) if *asked == job) {
            match found {
                Ok(found) => self.hand_in(found),
                Err(lost) => self.lost(lost),
            }
        } else if self.play.as_ref().is_some_and(|play| play.switching == Some(job)) {
            self.switched(found);
        } else if matches!(self.ahead.next, Next::Finding { job: asked, .. } if asked == job) {
            self.prepared(found);
        }
    }
}

//! What the user does with the queue.

use au_contracts::engine::{ItemOrigin, MixKind, NoticeLevel, PlayTarget, QueueEntry, QueueIntent, ShuffleMode, Start};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::TrackId;
use fastrand::Rng;

use super::Player;
use super::stage::{Over, Stage, Wish};
use crate::handlers::playback::Saved;
use crate::handlers::playback::message::{Done, Effect, Question};
use crate::handlers::queue::entries::Gone;

/// Earlier than this, "previous" goes to the song before. Later it starts this one again.
const BACK_MS: u32 = 3_000;
/// Skips that follow each other faster than this belong together.
const HURRY_MS: u64 = 250;

/// Whatever needs the queue as the intent before it leaves it. These are carried out in the order in which they came,
/// also when one of them has to ask the library or a source first.
///
/// All others overtake them. Nobody waits with a press on pause until a slow server has named the songs of a mix.
pub struct Waiting {
    step: Step,
    list: Vec<QueueEntry>,
    /// What the user wants after it. Who presses pause in the meantime gets the new songs, but no sound.
    wish: Option<Wish>,
    /// Somebody still looks for its songs.
    job: Option<u64>,
}

pub enum Step {
    Next,
    Previous,
    Park(tokio::sync::oneshot::Sender<bool>),
    Play {
        start: Start,
        shuffle: Option<ShuffleMode>,
        radio: Option<TrackId>,
    },
    PlayNext,
    Append,
    /// It needs no songs from the library.
    Edit(QueueIntent),
}

// ---- one after the other ------------------------------------------------------------------------------------

impl Player {
    pub(super) fn queue(&mut self, intent: QueueIntent) {
        // A deliberate queue edit takes precedence over an empty-queue Play request.
        if self.play.is_none() && matches!(self.ahead.next, super::Next::Asking { .. }) {
            self.drop_ahead();
            self.wish = Wish::Stop;
        }
        match intent {
            QueueIntent::Play { what, start, shuffle } => {
                if let Start::Bookmark { ms } = start {
                    let PlayTarget::Tracks(ids) = &what else { return };
                    let [track] = ids.as_slice() else { return };
                    if self.line.is_empty()
                        && !self.parking
                        && self
                            .play
                            .as_ref()
                            .is_some_and(|play| play.track == *track && play.over.is_none())
                    {
                        self.seek(ms);
                        // This came from Play, not a scrub of a paused player.
                        if !self.is_going() {
                            self.press_play();
                        }
                        return;
                    }
                }
                let radio = match &what {
                    PlayTarget::Mix(MixKind::SongRadio { seed } | MixKind::VibeRadio { seed }) => Some(*seed),
                    _ => None,
                };
                self.in_turn(Step::Play { start, shuffle, radio }, Some(what));
            }
            QueueIntent::PlayNext { what } => self.in_turn(Step::PlayNext, Some(what)),
            QueueIntent::Append { what } => self.in_turn(Step::Append, Some(what)),
            intent => self.in_turn(Step::Edit(intent), None),
        }
    }

    pub(super) fn in_turn(&mut self, step: Step, what: Option<PlayTarget>) {
        let begins = matches!(step, Step::Play { .. } | Step::Edit(QueueIntent::JumpTo { .. }));
        let waiting = Waiting {
            step,
            list: Vec::new(),
            wish: begins.then_some(Wish::Play),
            job: what.map(|what| self.ask(Question::Expand(what))),
        };
        self.line.push_back(waiting);
        self.go_through_line();
    }

    /// The songs of one of them are there.
    pub(super) fn expanded(&mut self, job: u64, list: Result<Vec<QueueEntry>, CoreError>) {
        let Some(place) = self.line.iter().position(|waiting| waiting.job == Some(job)) else {
            return;
        };
        match list {
            Ok(list) => {
                let waiting = &mut self.line[place];
                waiting.list = list;
                waiting.job = None;
            }
            Err(error) => {
                self.line.remove(place);
                self.out.push(Effect::Report(error));
            }
        }
        self.go_through_line();
    }

    fn go_through_line(&mut self) {
        while self.line.front().is_some_and(|waiting| waiting.job.is_none()) {
            if let Some(waiting) = self.line.pop_front() {
                self.carry_out(waiting);
            }
        }
    }

    /// What the user wants also counts for the songs that are still on their way.
    pub(super) fn tell_line(&mut self, wish: Wish) {
        for waiting in &mut self.line {
            waiting.wish = waiting.wish.map(|_| wish);
        }
    }

    /// What will be wanted when all of them are through. `None`: whatever is wanted now.
    pub(super) fn wish_of_line(&self) -> Option<Wish> {
        self.line.iter().rev().find_map(|waiting| waiting.wish)
    }

    fn carry_out(&mut self, waiting: Waiting) {
        let Waiting { step, list, wish, .. } = waiting;
        match step {
            Step::Next => self.next_song(),
            Step::Previous => self.previous_song(),
            Step::Park(done) => {
                let plays = self.is_going();
                self.parking = true;
                self.set_radio(None);
                self.drop_ahead();
                self.turn(false);
                self.pause();
                // Ignore late events for this load, including an end during the fade.
                self.enter(|_| Stage::Resting);
                // Even shutdown during the fade must not count a suspended song.
                if let Some(play) = &mut self.play {
                    play.heard_since = None;
                }
                let _ = done.send(plays);
            }
            Step::Edit(intent) => self.edit(intent, wish),
            Step::Play { .. } | Step::PlayNext | Step::Append if list.is_empty() => {
                self.say(NoticeLevel::Info, "queue.nothing-to-play");
            }
            Step::Play { start, shuffle, radio } => {
                self.set_radio(radio);
                self.play_list(list, start, shuffle, wish);
            }
            Step::PlayNext => {
                self.entries.play_next(list);
                self.keep_up();
            }
            Step::Append => {
                self.discard_autoplay();
                self.entries.append(list);
                self.keep_up();
            }
        }
    }
}

// ---- another song -------------------------------------------------------------------------------------------

impl Player {
    fn play_list(&mut self, list: Vec<QueueEntry>, start: Start, shuffle: Option<ShuffleMode>, wish: Option<Wish>) {
        let shuffle = shuffle.unwrap_or(self.entries.shuffle());
        let seed = self.rng().u64(..);
        let mut start_ms = 0;
        let place = match start {
            Start::Bookmark { ms } => {
                let [entry] = list.as_slice() else { return };
                start_ms = if entry.duration_ms > 0 {
                    ms.min(entry.duration_ms)
                } else {
                    ms
                };
                Some(0)
            }
            Start::Place { index } => Some(index as usize),
            // The list may have changed since the user has seen it, but the song is still the one they meant.
            Start::Song { id } => Some(list.iter().position(|entry| entry.track == id).unwrap_or(0)),
            // Let the draw choose the first song too, so skip and recency rules apply.
            _ => None,
        };
        self.end_play(Over::Left);
        self.entries.replace(
            list,
            place,
            shuffle,
            seed,
            self.around.shuffle_rules,
            self.around.unix_ms,
        );
        self.choose(wish, start_ms);
    }

    /// Somebody has chosen the song that is the current one now.
    fn choose(&mut self, wish: Option<Wish>, start_ms: u32) {
        self.failures = 0;
        self.not_before = 0;
        self.wish = wish.unwrap_or(self.wish);
        self.take_up(start_ms);
    }

    /// Whether it plays or not stays as it is, as media keys everywhere do it.
    fn next_song(&mut self) {
        let Some(was_over) = self.play.as_ref().map(|play| play.over.is_some()) else {
            return;
        };
        self.hurry();
        self.end_play(Over::Left);
        if !was_over
            && let Some(play) = &self.play
            && play.heard_ms < 20_000
        {
            self.radio_skip(play.track);
        }
        if self.entries.skip() {
            self.take_up(0);
        } else if !was_over {
            self.enter(|_| Stage::RunningOut);
        }
    }

    fn previous_song(&mut self) {
        if self.play.is_none() {
            return;
        }
        let is_early = self.clock.at(self.around.mono_ms) < BACK_MS;
        if is_early && self.entries.back() {
            self.hurry();
            self.take_up(0);
        } else {
            self.seek(0);
        }
    }

    /// Who skips from song to song does not want to hear all of them, and no server wants to send them. The first skip
    /// counts at once. One that follows it quickly waits a moment, whether it was the last.
    fn hurry(&mut self) {
        let mono_ms = self.around.mono_ms;
        let is_quick = self.skipped_at.is_some_and(|at| mono_ms < at + HURRY_MS);
        self.not_before = if is_quick { mono_ms + HURRY_MS } else { 0 };
        self.skipped_at = Some(mono_ms);
        self.failures = 0;
    }
}

// ---- another order ------------------------------------------------------------------------------------------

impl Player {
    fn edit(&mut self, intent: QueueIntent, wish: Option<Wish>) {
        let active = self.entries.id();
        let done = match intent {
            QueueIntent::Remove { queue, ordinals } if queue == active => self.entries.remove(&ordinals),
            QueueIntent::Move { queue, ordinal, before } if queue == active => self.entries.move_item(ordinal, before),
            QueueIntent::JumpTo { queue, ordinal } if queue == active => {
                let done = self.entries.jump(ordinal);
                if done.is_ok() {
                    self.choose(wish, 0);
                }
                done
            }
            QueueIntent::Clear { queue } if queue == active => {
                self.entries.clear(self.around.shuffle_rules, self.around.unix_ms);
                Ok(())
            }
            QueueIntent::SetShuffle { mode } => {
                self.entries
                    .set_shuffle(mode, self.around.shuffle_rules, self.around.unix_ms);
                Ok(())
            }
            QueueIntent::SetRepeat { mode } => {
                self.entries.set_repeat(mode);
                Ok(())
            }
            // It was meant for a queue that does not play any more.
            QueueIntent::Remove { .. }
            | QueueIntent::Move { .. }
            | QueueIntent::JumpTo { .. }
            | QueueIntent::Clear { .. } => Ok(()),
            _ => {
                self.not_here_yet();
                Ok(())
            }
        };
        match done {
            Ok(()) => self.keep_up(),
            Err(Gone) => self.say(NoticeLevel::Info, "queue.changed"),
        }
    }

    /// Turning autoplay off or extending the queue by hand leaves the current play and all chosen songs alone.
    pub fn discard_autoplay(&mut self) {
        if matches!(self.ahead.next, super::Next::Asking { .. }) {
            self.drop_ahead();
        }
        let pending: Vec<_> = self
            .entries
            .behind()
            .filter_map(|(ordinal, entry)| (entry.origin == ItemOrigin::Autoplay).then_some(ordinal))
            .collect();
        if !pending.is_empty() {
            let _ = self.entries.remove(&pending);
        }
    }

    /// The queue has changed. When the song that played is not in it any more, the one behind it has taken its place.
    fn keep_up(&mut self) {
        if self.entries.count() == 0 {
            self.set_radio(None);
        }
        let current = self.entries.current().map(|(entry, _)| entry);
        if self.play.as_ref().map(|play| play.entry) != current {
            self.take_up(0);
        }
    }

    /// Another queue, or the one from last time.
    pub(super) fn bring_back(&mut self, saved: Saved, plays: bool, done: Done) {
        self.set_dsp(saved.dsp.clone());
        if !plays && self.is_going() {
            let error = CoreError::new(ErrorCode::Conflict, "something else plays already");
            let _ = done.send(Err(error)); // whoever asked has gone
            return;
        }
        let jobs = self.line.drain(..).filter_map(|waiting| waiting.job);
        self.out.extend(jobs.map(Effect::Forget));
        let ms = saved.position_ms;
        let seed = self.rng().u64(..);
        self.set_radio(None);
        self.drop_ahead(); // the same ordinal in another queue can name a different song
        self.parking = false;
        self.skipped_at = None;
        if self.entries.id() != saved.queue
            && let Some(play) = &mut self.play
        {
            play.heard_since = None;
        }
        self.entries
            .bring_back(saved, seed, self.around.shuffle_rules, self.around.unix_ms);
        self.failures = 0;
        self.not_before = 0;
        self.wish = if plays { Wish::Play } else { Wish::Pause };
        self.take_up(ms);
        self.brought_back = Some(done);
    }

    /// Made from the clock and what has happened so far. A test sees the same order every time.
    fn rng(&self) -> Rng {
        Rng::with_seed((self.around.unix_ms as u64).wrapping_add(self.last_job))
    }
}

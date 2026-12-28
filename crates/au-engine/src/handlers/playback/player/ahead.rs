//! What comes after the current song. It is prepared while this one plays, so that nobody hears a gap.

use au_contracts::audio::PlayToken;
use au_contracts::engine::{Notice, NoticeLevel, QueueEntry, RepeatMode};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, VersionId};
use au_contracts::model::AudioFormat;

use super::Player;
use super::stage::{Load, Over, Stage, Wish};
use crate::handlers::playback::find::{Found, Lost, Search};
use crate::handlers::playback::message::{Effect, Question};
use crate::spine::Event;

/// When nobody can play so many songs in a row, there is something wrong that has nothing to do with them. Then nothing
/// is prepared any more, and at the end of the current song all of them get another chance.
const MOST_PASSED: usize = 3;

#[derive(Default)]
pub struct Ahead {
    pub next: Next,
    /// Entries that nobody can play. They are left out, and the user reads about them when it is their turn.
    pub passed: Vec<Passed>,
    /// The source took too long to answer for this entry. It is asked again when it is the entry's turn.
    pub slow: Option<u32>,
    /// Somebody was asked already what goes on after this song.
    pub asked: bool,
    radio: Option<Radio>,
}

struct Radio {
    seed: TrackId,
    skipped: Option<TrackId>,
    /// Ask once per queue revision, including when the library has no fresh songs.
    revision: Option<u64>,
    job: Option<u64>,
}

pub struct Passed {
    entry: u32,
    notice: Notice,
}

#[derive(Default)]
pub enum Next {
    /// Nobody has looked, or there is nothing.
    #[default]
    Unknown,
    /// Somebody looks for something that can be played.
    Finding {
        entry: u32,
        track: TrackId,
        job: u64,
        tried: Vec<VersionId>,
    },
    Ready(Ready),
    /// The queue runs out. Somebody thinks about what would fit.
    Asking {
        job: u64,
    },
}

pub struct Ready {
    pub entry: u32,
    pub found: Box<Found>,
    pub tried: Vec<VersionId>,
    /// The backend has it under this name. `None`: it still has to get it.
    pub token: Option<PlayToken>,
    /// Its format and length, when the backend has opened it.
    pub opened: Option<(AudioFormat, u32)>,
}

impl Ahead {
    /// Another song has become the current one. What was found may still be good for it.
    pub fn forget_song(&mut self) {
        self.passed.clear();
        self.slow = None;
        self.asked = false;
    }
}

// ---- preparing ----------------------------------------------------------------------------------------------

impl Player {
    pub(super) fn set_radio(&mut self, seed: Option<TrackId>) {
        if let Some(job) = self.ahead.radio.take().and_then(|radio| radio.job) {
            self.out.push(Effect::Forget(job));
        }
        if matches!(self.ahead.next, Next::Asking { .. }) {
            self.drop_ahead();
        }
        self.ahead.radio = seed.map(|seed| Radio {
            seed,
            skipped: None,
            revision: None,
            job: None,
        });
    }

    pub(super) fn radio_skip(&mut self, track: TrackId) {
        if let Some(radio) = &mut self.ahead.radio {
            radio.skipped = Some(track);
            radio.revision = None;
        }
    }

    fn refill_radio(&mut self) {
        let Some(radio) = &self.ahead.radio else { return };
        let revision = self.entries.revision();
        if radio.job.is_some() || radio.revision == Some(revision) || !self.radio_needs_songs() {
            return;
        }
        let request = Question::Refill {
            seed: radio.seed,
            heard: self.entries.tracks(),
            skipped: radio.skipped,
        };
        let job = self.ask(request);
        if let Some(radio) = &mut self.ahead.radio {
            radio.job = Some(job);
            radio.revision = Some(revision);
        }
    }

    fn radio_needs_songs(&self) -> bool {
        !matches!(self.stage(), None | Some(Stage::Resting | Stage::Failed(_)))
            && !self.around.until.this_song
            && !self.around.until.this_queue
            && self.entries.repeat() == RepeatMode::Off
            && self
                .entries
                .place()
                .is_some_and(|place| self.entries.count() - place <= 6)
    }

    /// Prepares what comes after the current song as soon as that one is open, and anew when something else shall come.
    pub(super) fn look_ahead(&mut self) {
        let (under_way, open) = match self.stage() {
            None | Some(Stage::Resting | Stage::Failed(_)) => (false, false),
            Some(Stage::Loaded(load)) => (true, load.open),
            Some(Stage::RunningOut | Stage::Finding { .. } | Stage::CutOff(_)) => (true, false),
        };
        let wanted = if under_way { self.wanted() } else { None };
        let is_wanted = |entry: u32| wanted.is_some_and(|(wanted, _)| wanted == entry);
        let still_good = match &self.ahead.next {
            Next::Unknown => true,
            Next::Finding { entry, .. } => is_wanted(*entry),
            // The backend itself says when it needs a new address.
            Next::Ready(ready) => {
                is_wanted(ready.entry) && (ready.token.is_some() || !ready.found.has_expired(self.around.unix_ms))
            }
            Next::Asking { .. } => self.waiting_for_first_song() || (under_way && self.runs_out()),
        };
        if !still_good {
            self.drop_ahead();
        }
        if !open {
            return;
        }
        self.refill_radio();
        if matches!(&self.ahead.next, Next::Ready(ready) if ready.token.is_none()) {
            self.hand_over();
        } else if matches!(self.ahead.next, Next::Unknown) {
            match wanted {
                Some((entry, track)) if self.ahead.passed.len() < MOST_PASSED && self.ahead.slow != Some(entry) => {
                    self.prepare(entry, track, Vec::new(), true)
                }
                None if self.runs_out() && !self.ahead.asked => self.ask_for_more(),
                _ => {}
            }
        }
    }

    /// The entry that comes when the current song ends and nobody does anything.
    fn wanted(&self) -> Option<(u32, TrackId)> {
        if self.around.until.this_song {
            return None;
        }
        // A queue timer takes one pass through the remaining entries, even with repeat on.
        if self.around.until.this_queue {
            return self
                .entries
                .behind()
                .find(|(entry, _)| !self.ahead.passed.iter().any(|passed| passed.entry == *entry))
                .map(|(entry, song)| (entry, song.track));
        }
        let passed: Vec<u32> = self.ahead.passed.iter().map(|passed| passed.entry).collect();
        self.entries.next_but(&passed)
    }

    /// Nothing stands behind the current entry, but the music may go on.
    fn runs_out(&self) -> bool {
        let until = self.around.until;
        self.ahead.radio.is_none() && !until.this_song && !until.this_queue && self.entries.next_but(&[]).is_none()
    }

    fn prepare(&mut self, entry: u32, track: TrackId, tried: Vec<VersionId>, allow_saver: bool) {
        let current = self.play.as_ref().and_then(|play| self.songs.get(play.track));
        let search = Search {
            track,
            tried: tried.clone(),
            allow_saver,
            prefer: self.picked.get(&track).copied(),
            after: current.cloned().map(Box::new),
        };
        let job = self.ask(Question::Find(search));
        self.ahead.next = Next::Finding {
            entry,
            track,
            job,
            tried,
        };
    }

    /// The answer to `prepare`.
    pub(super) fn prepared(&mut self, found: Result<Box<Found>, Lost>) {
        let Next::Finding {
            entry, track, tried, ..
        } = std::mem::take(&mut self.ahead.next)
        else {
            return;
        };
        match found {
            Ok(found) => {
                self.ahead.next = Next::Ready(Ready {
                    entry,
                    found,
                    tried,
                    token: None,
                    opened: None,
                });
            }
            Err(Lost::Versions(Some(error)))
                if error.code == ErrorCode::Timeout
                    || (cfg!(target_os = "android") && super::super::find::source_failure(&error)) =>
            {
                self.ahead.slow = Some(entry)
            }
            // The song before it plays on and notices nothing, and nobody counts this as a failure.
            Err(lost) => {
                let key = match lost {
                    Lost::Song(_) => "playback.gone",
                    Lost::Versions(None) if tried.is_empty() => "playback.nobody-has",
                    Lost::Versions(_) => "playback.skipped",
                };
                let notice = self.about(key, track);
                self.ahead.passed.push(Passed { entry, notice });
            }
        }
    }

    fn hand_over(&mut self) {
        let Next::Ready(mut ready) = std::mem::take(&mut self.ahead.next) else {
            return;
        };
        let token = self.new_token(&ready.found);
        ready.token = Some(token);
        self.out
            .push(Effect::Preload(Some(ready.found.item(token, ready.found.mix))));
        self.ahead.next = Next::Ready(ready);
    }

    /// The backend gets something new and shall not go on from there to what it was given for the old one. What was
    /// found stays good, and it gets it again.
    pub(super) fn take_back(&mut self) {
        if let Next::Ready(ready) = &mut self.ahead.next
            && ready.token.take().is_some()
        {
            ready.opened = None;
            self.out.push(Effect::Preload(None));
        }
    }

    /// The backend cannot play what it was given for later. Another version steps in, or the next song.
    pub(super) fn next_failed(&mut self, error: &CoreError) {
        let Next::Ready(ready) = std::mem::take(&mut self.ahead.next) else {
            return;
        };
        let version = ready.found.version.id;
        tracing::debug!(version = version.0, code = ?error.code, "the next song failed: {}", error.message);
        self.out.push(Effect::Preload(None));
        if cfg!(target_os = "android") && super::super::find::source_failure(error) {
            self.ahead.slow = Some(ready.entry);
            return;
        }
        let mut tried = ready.tried;
        if !ready.found.substitute && !ready.found.has_expired(self.around.unix_ms) {
            tried.push(version);
        }
        self.prepare(ready.entry, ready.found.track.id, tried, false);
    }

    pub(super) fn drop_ahead(&mut self) {
        match std::mem::take(&mut self.ahead.next) {
            Next::Ready(ready) if ready.token.is_some() => self.out.push(Effect::Preload(None)),
            Next::Finding { job, .. } | Next::Asking { job } => self.out.push(Effect::Forget(job)),
            Next::Ready(_) | Next::Unknown => {}
        }
    }
}

// ---- when the song is over ----------------------------------------------------------------------------------

impl Player {
    /// The song came to its end, and the backend has gone on by itself, without a gap.
    pub(super) fn advanced(&mut self, to: PlayToken) {
        self.deck = Some(to);
        let wanted = self.wanted().map(|(entry, _)| entry);
        match std::mem::take(&mut self.ahead.next) {
            Next::Ready(ready) if ready.token == Some(to) && wanted == Some(ready.entry) => {
                self.announce_passed();
                self.entries.go_to(ready.entry);
                self.take_up(ready.found.mix.map_or(0, |mix| mix.in_ms));
                let (format, length) = ready.opened.unzip();
                if let Some(length) = length.filter(|length| *length > 0) {
                    self.clock.end_ms = length;
                }
                if let Some(play) = &mut self.play {
                    play.tried = ready.tried;
                }
                self.enter(|_| Stage::Loaded(Load::following(to, ready.found, format)));
                self.first_sound();
            }
            // The queue has changed in the same moment, so this is not what shall be heard.
            other => {
                self.ahead.next = other;
                self.go_on();
            }
        }
    }

    /// The song came to its end, and the backend had nothing behind it.
    pub(super) fn go_on(&mut self) {
        if self.around.until.this_song {
            return self.rest();
        }
        if self.ahead.passed.len() >= MOST_PASSED {
            self.ahead.passed.clear();
        }
        match self.wanted() {
            Some((entry, _)) => {
                self.announce_passed();
                self.entries.go_to(entry);
                self.take_up(0);
            }
            None => self.enter(|_| Stage::RunningOut),
        }
    }

    /// The last song is over. Something may stand behind it by now, or somebody knows what fits.
    pub(super) fn run_out(&mut self) {
        if !matches!(self.stage(), Some(Stage::RunningOut)) {
            return;
        }
        let until = self.around.until;
        if until.this_song {
            return self.rest();
        }
        let finished = self.play.as_ref().is_some_and(|play| play.over == Some(Over::Finished));
        let goes_on = if until.this_queue {
            // Do not wrap to the beginning when wanted() found no more entries.
            if let Some((entry, _)) = self.wanted() {
                self.entries.go_to(entry);
                true
            } else {
                false
            }
        } else if finished {
            self.entries.finish()
        } else {
            self.entries.skip()
        };
        if goes_on {
            self.take_up(0);
        } else if !until.this_queue && self.ahead.radio.is_some() {
            self.refill_radio();
            if self.ahead.radio.as_ref().is_some_and(|radio| radio.job.is_none()) {
                self.out.push(Effect::Tell(Event::QueueEnded));
                self.rest();
            }
        } else if finished && !until.this_queue && !self.ahead.asked {
            self.ask_for_more();
        } else if until.this_queue || !matches!(self.ahead.next, Next::Asking { .. }) {
            self.out.push(Effect::Tell(Event::QueueEnded));
            self.rest();
        }
    }

    fn waiting_for_first_song(&self) -> bool {
        self.play.is_none()
            && self.wish == Wish::Play
            && self.entries.count() == 0
            && self.line.is_empty()
            && !self.parking
    }

    pub(super) fn ask_for_more(&mut self) {
        self.drop_ahead();
        let heard = self.entries.tracks();
        let job = self.ask(Question::More(heard));
        self.ahead.next = Next::Asking { job };
        self.ahead.asked = true;
    }

    /// Only the queue that asked can use an answer. A refill runs alongside the ordinary preload.
    pub(super) fn more(&mut self, job: u64, list: Vec<QueueEntry>) {
        let needed = self.ahead.radio.is_some() && self.radio_needs_songs();
        if let Some(radio) = &mut self.ahead.radio
            && radio.job == Some(job)
        {
            radio.job = None;
            if !needed || radio.revision != Some(self.entries.revision()) {
                radio.revision = None;
                return;
            }
            if !list.is_empty() {
                radio.skipped = None;
                self.entries.append(list);
            }
            return;
        }
        if !matches!(self.ahead.next, Next::Asking { job: asked } if asked == job) {
            return;
        }
        self.ahead.next = Next::Unknown;
        if self.waiting_for_first_song() {
            if list.is_empty() {
                self.wish = Wish::Stop;
                self.say(NoticeLevel::Info, "queue.empty");
            } else {
                self.failures = 0;
                self.entries.append(list);
                self.entries.start_over();
                self.take_up(0);
            }
            return;
        }
        let active = matches!(self.stage(), Some(Stage::Loaded(_) | Stage::RunningOut));
        if active && !list.is_empty() && self.runs_out() {
            self.entries.append(list);
        }
    }

    /// Nothing comes after this song. When it could not be played, that is what the user sees.
    pub(super) fn rest(&mut self) {
        let Some(play) = &mut self.play else { return };
        if let Some(error) = play.error.take() {
            play.over = Some(Over::Stopped); // who presses play now means this song
            self.enter(|_| Stage::Failed(error));
        } else {
            self.wish = Wish::Stop;
            self.clock.set(0, self.around.mono_ms);
            self.enter(|_| Stage::Resting);
        }
    }

    /// These songs are left out now.
    fn announce_passed(&mut self) {
        let passed = self.ahead.passed.drain(..);
        self.out
            .extend(passed.map(|passed| Effect::Say(Box::new(passed.notice))));
    }
}

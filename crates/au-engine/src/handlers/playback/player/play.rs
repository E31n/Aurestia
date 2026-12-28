//! One play of a song: how it begins, goes on and ends.

use au_contracts::audio::PlayToken;
use au_contracts::engine::PlayStatus;

use super::ahead::Next;
use super::stage::{Load, Over, Play, Stage, Wish};
use super::{Loaded, Player};
use crate::handlers::playback::find::{Found, Search};
use crate::handlers::playback::message::{Effect, Question};
use crate::spine::Event;

/// So many loads are remembered: a stream may only be stored completely after its song is over.
const REMEMBERED: usize = 16;

// ---- where it stands ----------------------------------------------------------------------------------------

impl Player {
    pub(super) fn stage(&self) -> Option<&Stage> {
        self.play.as_ref().map(|play| &play.stage)
    }

    pub(super) fn load(&self) -> Option<&Load> {
        self.stage().and_then(Stage::load)
    }

    /// Nothing when the token is an old one: what the backend says about it is old as well.
    pub(super) fn load_of(&mut self, token: PlayToken) -> Option<&mut Load> {
        let load = self.play.as_mut()?.stage.load_mut()?;
        (load.token == token).then_some(load)
    }

    pub fn status(&self) -> PlayStatus {
        let Some(play) = &self.play else {
            return PlayStatus::Idle;
        };
        match (&play.stage, self.wish) {
            (Stage::Failed(_), _) => PlayStatus::Failed,
            (Stage::CutOff(_), _) | (_, Wish::Pause) => PlayStatus::Paused,
            (_, Wish::Stop) => PlayStatus::Idle,
            (Stage::Loaded(load), Wish::Play) if load.waiting_since.is_some() => PlayStatus::Buffering,
            (Stage::Loaded(load), Wish::Play) if load.runs => PlayStatus::Playing,
            (_, Wish::Play) if play.heard_since.is_some() => PlayStatus::Buffering,
            (_, Wish::Play) => PlayStatus::Loading,
        }
    }
}

// ---- how it goes on -----------------------------------------------------------------------------------------

impl Player {
    /// The next stage of the current play. What somebody still worked on for the old one is called off, and what was
    /// heard of a load that goes is added up.
    pub(super) fn enter(&mut self, next: impl FnOnce(Option<Load>) -> Stage) {
        let Some(play) = &mut self.play else { return };
        let old = std::mem::take(&mut play.stage);
        let from = old.name();
        let (load, job) = old.take_apart();
        let heard = load.as_ref().map(|load| (load.token, load.heard_ms));
        play.stage = next(load);
        if let Some((token, heard_ms)) = heard
            && play.stage.load().is_none_or(|load| load.token != token)
        {
            play.heard_ms = play.heard_ms.saturating_add(heard_ms);
        }
        let called_off = [job, play.switching.take()];
        self.out.extend(called_off.into_iter().flatten().map(Effect::Forget));
        tracing::debug!(play = play.id, from, to = play.stage.name(), "the player");
    }

    /// The current entry of the queue, from `ms` on: now, or when somebody wants to hear it. What was there before it
    /// is over.
    pub(super) fn take_up(&mut self, ms: u32) {
        self.end_play(Over::Left);
        self.ahead.forget_song();
        let current = self
            .entries
            .current()
            .map(|(entry, song)| (entry, song.track, song.duration_ms));
        self.play = current.map(|(entry, track, _)| Play::new(self.last_play + 1, entry, track));
        self.clock.set(ms, self.around.mono_ms);
        self.clock.end_ms = current.map_or(0, |(_, _, duration_ms)| duration_ms);
        if self.play.is_some() {
            self.last_play += 1;
        } else {
            self.wish = Wish::Stop;
        }
    }

    /// For good. Whoever was told of its beginning is told of its end, once.
    pub(super) fn end_play(&mut self, over: Over) {
        if self.play.as_ref().is_none_or(|play| play.over.is_some()) {
            return;
        }
        self.enter(|_| Stage::Resting);
        if over == Over::Finished {
            self.failures = 0;
        }
        let Some(play) = &mut self.play else { return };
        play.over = Some(over);
        if let Some(started_at) = play.heard_since.take()
            && let Some((version, _)) = play.version
        {
            self.out.push(Effect::Tell(Event::PlayEnded {
                play: play.id,
                track: play.track,
                version,
                started_at,
                heard_ms: play.heard_ms,
                completed: over == Over::Finished,
            }));
        }
    }

    /// Starts the current song when somebody wants to hear it and nobody has done anything for it yet.
    pub(super) fn begin(&mut self) {
        if !self.is_wanted() || self.around.mono_ms < self.not_before {
            return;
        }
        if let Some(over) = self.play.as_ref().and_then(|play| play.over) {
            // It was played already. What stands behind it by now is meant, else the same song once more. Who has moved
            // the seek bar since then wants this one in any case.
            let from_ms = self.clock.ms;
            let goes_on = from_ms == 0
                && match over {
                    Over::Finished => self.entries.finish(),
                    Over::Left => self.entries.skip(),
                    Over::Stopped => false,
                };
            self.take_up(if goes_on { 0 } else { from_ms });
        }
        let Some(play) = &mut self.play else { return };
        match std::mem::take(&mut self.ahead.next) {
            // It was prepared while the song before it was playing.
            Next::Ready(ready) if ready.entry == play.entry && !ready.found.has_expired(self.around.unix_ms) => {
                // The backend goes on with what it has of it already.
                play.tried = ready.tried;
                self.hand_in(ready.found);
            }
            Next::Finding { entry, job, tried, .. } if entry == play.entry => {
                play.tried = tried;
                self.enter(|_| Stage::Finding { job });
            }
            // Whatever it is, it was meant to follow another song.
            other => {
                self.ahead.next = other;
                self.drop_ahead();
                self.find();
            }
        }
    }

    /// Whether the current song only waits for somebody to begin.
    pub(super) fn is_wanted(&self) -> bool {
        self.wish == Wish::Play && matches!(self.stage(), Some(Stage::Resting))
    }

    /// Looks for something that can be played, from the place where the song is.
    pub(super) fn find(&mut self) {
        let Some(play) = &self.play else { return };
        let search = Search {
            track: play.track,
            allow_saver: !self.load().is_some_and(|load| load.found.substitute),
            tried: play.tried.clone(),
            prefer: self.picked.get(&play.track).copied(),
            after: None,
        };
        let job = self.ask(Question::Find(search));
        self.enter(|_| Stage::Finding { job });
    }

    /// Gives the backend something to play, in the place of whatever it has.
    pub(super) fn hand_in(&mut self, found: Box<Found>) {
        let token = self.new_token(&found);
        let autoplay = self.wish == Wish::Play;
        self.take_back();
        self.out.push(Effect::Load {
            item: found.item(token, None),
            start_ms: self.clock.at(self.around.mono_ms),
            autoplay,
        });
        self.deck = Some(token);
        self.enter(|_| Stage::Loaded(Load::new(token, found, autoplay)));
    }

    /// Takes away what nobody wants to hear any more.
    pub(super) fn clear_deck(&mut self) {
        if self.deck.is_some() && self.load().is_none() {
            self.deck = None;
            self.take_back();
            self.out.push(Effect::Stop);
        }
    }

    /// The backend shall do what the user wants.
    pub(super) fn obey(&mut self) {
        if matches!(self.stage(), Some(Stage::Loaded(_))) {
            self.turn(self.wish == Wish::Play);
        }
    }

    pub(super) fn turn(&mut self, on: bool) {
        let load = self.play.as_mut().and_then(|play| play.stage.load_mut());
        if let Some(load) = load
            && load.will_run() != on
        {
            load.asked = Some(on);
            self.out.push(if on { Effect::Play } else { Effect::Pause });
        }
    }

    /// The song is heard, for the first time or after a new load.
    pub(super) fn first_sound(&mut self) {
        let Some(play) = &mut self.play else { return };
        let Some(load) = play.stage.load() else { return };
        let version = &load.found.version;
        play.version = Some((version.id, version.source));
        play.error = None;
        if play.heard_since.is_none() {
            play.heard_since = Some(self.around.unix_ms);
            self.out.push(Effect::Tell(Event::PlayStarted {
                play: play.id,
                track: play.track,
                version: version.id,
                at: self.around.unix_ms,
            }));
        }
    }

    /// Under this name the backend gets it.
    pub(super) fn new_token(&mut self, found: &Found) -> PlayToken {
        self.last_token += 1;
        let token = PlayToken(self.last_token);
        if self.loads.len() == REMEMBERED
            && let Some(job) = self.loads.pop_back().and_then(|load| load.measuring)
        {
            self.out.push(Effect::Forget(job));
        }
        self.loads.push_front(Loaded {
            token,
            track: found.track.id,
            format: found.format(),
            substitute: found.substitute,
            original: (!found.transcoded).then_some(found.version.id),
            unmeasured: (!found.substitute && found.track.duration_ms == 0).then_some(found.version.id),
            measuring: None,
            hint_ms: None,
        });
        token
    }
}

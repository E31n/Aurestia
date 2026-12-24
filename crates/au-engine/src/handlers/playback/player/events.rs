//! What the backend says.

use au_contracts::audio::{AudioEvent, PlayToken};
use au_contracts::engine::NoticeLevel;
use au_contracts::model::AudioFormat;

use super::Player;
use super::ahead::Next;
use super::stage::{Over, Stage, Wish};
use crate::handlers::playback::message::Effect;
use crate::spine::Event;

/// Who has heard so much of a song could hear it. Those before it were no row of failures.
const REALLY_HEARD_MS: u32 = 3_000;

impl Player {
    /// Every event names a load. When that is not the current one any more, the event is old and says nothing.
    pub(super) fn audio(&mut self, event: AudioEvent) {
        match event {
            AudioEvent::Loaded {
                token,
                format,
                duration_ms,
            } => self.opened(token, format, duration_ms),
            AudioEvent::Started { token } => self.started(token),
            AudioEvent::Paused { token } => self.paused(token),
            AudioEvent::Position {
                token,
                seq,
                ms,
                at_mono_ms,
                heard_ms,
            } => {
                let is_new = self.heard(token, seq, heard_ms);
                if is_new {
                    let around = self.around;
                    self.clock.hear(ms, at_mono_ms, around.mono_ms, around.loops);
                }
            }
            AudioEvent::Waiting { token, on } => self.waiting(token, on),
            AudioEvent::Buffered { token, spans } => {
                if let Some(load) = self.load_of(token) {
                    load.buffered = spans;
                }
            }
            AudioEvent::Advanced { from, to, heard_ms } => self.advanced(from, to, heard_ms),
            AudioEvent::Ended { token, heard_ms } => {
                if let Some(load) = self.load_of(token) {
                    load.heard_ms = heard_ms;
                    self.deck = None;
                    self.end_play(Over::Finished);
                    self.go_on();
                }
            }
            AudioEvent::Failed { token, error } => {
                if self.load_of(token).is_some() {
                    self.load_failed(error);
                } else if matches!(&self.ahead.next, Next::Ready(ready) if ready.token == Some(token)) {
                    self.next_failed(&error);
                }
            }
            AudioEvent::Stored { token, path } => {
                // It may well be complete only after the next song has begun.
                let version = self.versions.iter().find(|(of, _)| *of == token);
                if let Some((_, version)) = version {
                    let version = *version;
                    self.out.push(Effect::Tell(Event::StreamStored { version, path }));
                }
            }
            AudioEvent::OutputsChanged { devices } => self.sound.outputs = devices,
            AudioEvent::OutputLost { .. } => self.output_lost(),
            _ => {}
        }
    }

    fn opened(&mut self, token: PlayToken, format: AudioFormat, duration_ms: u32) {
        if let Some(load) = self.load_of(token) {
            load.open = true;
            load.format = format;
            if duration_ms > 0 {
                self.clock.end_ms = duration_ms;
            }
        } else if let Next::Ready(ready) = &mut self.ahead.next
            && ready.token == Some(token)
        {
            ready.opened = Some((format, duration_ms));
        }
    }

    fn started(&mut self, token: PlayToken) {
        let Some(load) = self.load_of(token) else { return };
        load.open = true;
        load.runs = true;
        load.paused_itself = false;
        let by_itself = load.asked.is_none();
        load.asked = load.asked.filter(|on| !*on);
        if by_itself {
            // A phone call is over, or somebody has used the buttons of the backend itself.
            self.wish = Wish::Play;
            self.wait_anew();
            self.go_on_waiting_song();
        }
        self.first_sound();
    }

    fn paused(&mut self, token: PlayToken) {
        let was_wanted = self.wish == Wish::Play;
        let Some(load) = self.load_of(token) else { return };
        load.runs = false;
        let by_itself = load.asked.is_none();
        load.asked = load.asked.filter(|on| *on);
        if by_itself && was_wanted {
            load.paused_itself = true;
            self.wish = Wish::Pause;
        }
    }

    /// Whether the place is worth listening to: one from before the last seek is not, but what was heard counts.
    fn heard(&mut self, token: PlayToken, seq: u32, heard_ms: u32) -> bool {
        let Some(load) = self.load_of(token) else { return false };
        let goes_on = heard_ms > load.heard_ms;
        load.heard_ms = load.heard_ms.max(heard_ms);
        let (is_new, of_the_load) = (seq >= load.seq, load.heard_ms);
        if goes_on && let Some(play) = &mut self.play {
            play.silent_since = None;
            if play.heard_ms.saturating_add(of_the_load) >= REALLY_HEARD_MS {
                self.failures = 0;
            }
        }
        is_new
    }

    fn waiting(&mut self, token: PlayToken, on: bool) {
        let mono_ms = self.around.mono_ms;
        let Some(load) = self.load_of(token) else { return };
        load.waiting_since = if on { load.waiting_since.or(Some(mono_ms)) } else { None };
        if !on {
            self.go_on_waiting_song();
        }
    }

    /// The backend has what it needs again, before anybody had to look for a new address.
    fn go_on_waiting_song(&mut self) {
        if matches!(self.stage(), Some(Stage::CutOff(_))) {
            self.enter(|load| load.map_or(Stage::Resting, Stage::Loaded));
        }
    }

    /// It never goes on somewhere else by itself: not everybody around has to hear what was in the headphones. When
    /// somebody presses play after that, the backend plays on what is there.
    fn output_lost(&mut self) {
        // The backend may have told about its pause first.
        let is_news = self.wish == Wish::Play || self.load().is_some_and(|load| load.paused_itself);
        self.pause();
        self.turn(false); // right now: who presses play in the same moment has to wake it up again
        if is_news {
            self.say(NoticeLevel::Warning, "playback.output-lost");
        }
    }
}

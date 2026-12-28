//! What the backend says.

use au_contracts::audio::{AudioEvent, PlayToken};
use au_contracts::engine::NoticeLevel;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::model::AudioFormat;
use au_contracts::provider::StreamSource;

use super::Player;
use super::ahead::Next;
use super::stage::{Over, Stage, Wish};
use crate::handlers::playback::message::{Effect, Question};
use crate::spine::Event;

/// Who has heard so much of a song could hear it. Those before it were no row of failures.
const REALLY_HEARD_MS: u32 = 3_000;
/// A song that ends closer to its end than this was not cut short.
const NEARLY_OVER_MS: u32 = 1_000;

impl Player {
    /// Every event names a load. When that is not the current one any more, the event is old and says nothing.
    pub(super) fn audio(&mut self, event: AudioEvent) {
        match event {
            AudioEvent::Loaded {
                token,
                format,
                duration_ms,
            } => self.opened(token, format, duration_ms),
            AudioEvent::DurationHint { token, duration_ms } => {
                // Remember estimates on the token, including preloads. They must not
                // set clock.end_ms, which limits seeks and controls metadata refresh.
                if duration_ms > 0
                    && let Some(load) = self.loads.iter_mut().find(|load| load.token == token)
                    && load.unmeasured.is_some()
                {
                    load.hint_ms = Some(duration_ms);
                }
            }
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
            AudioEvent::DownloadProgress { token, percent } => {
                let now = self.around.mono_ms;
                if let Some(load) = self.load_of(token) {
                    load.download_percent = percent;
                    // The network task owns timeouts during the full download.
                    // Give the decoder a fresh wait interval when it completes.
                    if load.waiting_since.is_some() {
                        load.waiting_since = Some(now);
                    }
                }
            }
            AudioEvent::Buffered { token, spans } => {
                if let Some(load) = self.load_of(token) {
                    load.buffered = spans;
                }
            }
            AudioEvent::Advanced { from, to, heard_ms } => {
                if self.finished(from, heard_ms) {
                    self.advanced(to);
                }
            }
            AudioEvent::Ended { token, heard_ms } => {
                if self.finished(token, heard_ms) {
                    self.deck = None;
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
                self.measure(token, &path);
                let Some(load) = self.loads.iter().find(|load| load.token == token) else {
                    return;
                };
                if load.substitute {
                    return;
                }
                self.out.push(Effect::Tell(Event::StreamArrived {
                    track: load.track,
                    format: load.format,
                    path: path.clone(),
                }));
                // Whoever keeps it takes it for the file of this version. A smaller copy must never pass for that.
                if let Some(version) = load.original {
                    self.out.push(Effect::Tell(Event::StreamStored { version, path }));
                }
            }
            AudioEvent::OutputsChanged { devices } => {
                self.sound.outputs = devices;
                self.apply_profile();
            }
            AudioEvent::OutputLost { .. } => self.output_lost(),
            _ => {}
        }
    }

    fn measure(&mut self, token: PlayToken, path: &str) {
        let Some(index) = self.loads.iter().position(|load| load.token == token) else {
            return;
        };
        let load = &self.loads[index];
        if load.unmeasured.is_some() && load.measuring.is_none() {
            let job = self.ask(Question::Measure {
                token,
                path: path.to_owned(),
                format: load.format,
            });
            self.loads[index].measuring = Some(job);
        }
    }

    pub(super) fn measured(&mut self, job: u64, token: PlayToken, duration: Option<u32>) {
        let Some(load) = self
            .loads
            .iter_mut()
            .find(|load| load.token == token && load.measuring == Some(job))
        else {
            return;
        };
        load.measuring = None;
        if load.unmeasured.is_some()
            && let Some(ms) = duration.filter(|ms| *ms > 0)
        {
            self.learn_length(token, ms);
        }
    }

    fn learn_length(&mut self, token: PlayToken, duration_ms: u32) {
        let current = if let Some(load) = self.load_of(token) {
            let track = load.found.track.id;
            self.clock.end_ms = duration_ms;
            Some(track)
        } else if let Next::Ready(ready) = &mut self.ahead.next
            && ready.token == Some(token)
        {
            // Manual Next consumes Found under a fresh token. Automatic
            // advance instead promotes the already opened decoder.
            ready.found.track.duration_ms = duration_ms;
            if let Some((_, length)) = &mut ready.opened {
                *length = duration_ms;
            }
            Some(ready.found.track.id)
        } else {
            None
        };
        if let Some(load) = self.loads.iter_mut().find(|load| load.token == token)
            && let Some(version) = load.unmeasured.take()
        {
            if let Some(job) = load.measuring.take() {
                self.out.push(Effect::Forget(job));
            }
            // A completed file can still teach the library about its exact
            // version after the queue or track identity has changed.
            if let Some(track) = current {
                self.entries.learn_length(track, duration_ms);
            }
            self.out
                .push(Effect::Tell(Event::LengthLearned { version, duration_ms }));
        }
    }

    fn opened(&mut self, token: PlayToken, format: AudioFormat, duration_ms: u32) {
        let file = |source: &StreamSource| match source {
            StreamSource::File { path } if duration_ms == 0 => Some(path.clone()),
            _ => None,
        };
        let local = if let Some(load) = self.load_of(token) {
            load.open = true;
            load.format = format;
            file(&load.found.source)
        } else if let Next::Ready(ready) = &mut self.ahead.next
            && ready.token == Some(token)
        {
            ready.opened = Some((format, duration_ms));
            file(&ready.found.source)
        } else {
            return;
        };
        if duration_ms > 0 {
            self.learn_length(token, duration_ms);
        } else if let Some(path) = local {
            self.measure(token, &path);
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

    /// Whether the current song came to its end. `false` also when somebody was faster and wants something else: the
    /// backend knows it already, or will soon.
    fn finished(&mut self, token: PlayToken, heard_ms: u32) -> bool {
        let Some(load) = self.load_of(token) else { return false };
        load.heard_ms = heard_ms;
        let heard_before = self.play.as_ref().map_or(0, |play| play.heard_ms);
        let position = self.clock.at(self.around.mono_ms);
        // An unknown length is not evidence that a silent stream reached its end.
        let near_end = self.clock.end_ms != 0 && self.clock.end_ms.saturating_sub(position) <= NEARLY_OVER_MS;
        if heard_ms == 0 && heard_before == 0 && !near_end {
            // The file opens, but nothing is in it. When all of them are like that, nobody wants to run through the whole
            // queue, or in circles.
            self.load_failed(CoreError::new(ErrorCode::MediaUnplayable, "it ends without a sound"));
            return false;
        }
        self.end_play(Over::Finished);
        true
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

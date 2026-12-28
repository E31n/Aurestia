//! The sink tells us how far behind the writer the listener is. A run retains both its lengths
//! until it has been heard, even when a seek, a loop or a song boundary lies inside one device block.

use std::collections::VecDeque;

use au_contracts::audio::{AudioEvent, PlayToken};

use super::length::Run;
use super::{ms, scale};
use crate::tap::Tap;

#[derive(Clone, Copy)]
pub(crate) struct Cursor {
    pub token: PlayToken,
    pub seq: u32,
    pub frame: u64,
    pub heard: u64,
}

impl Cursor {
    pub fn position(self, rate: u32, at_mono_ms: u64) -> AudioEvent {
        AudioEvent::Position {
            token: self.token,
            seq: self.seq,
            ms: ms(self.frame, rate),
            at_mono_ms,
            heard_ms: ms(self.heard, rate),
        }
    }

    pub fn at_rate(self, from: u32, to: u32) -> Self {
        Self {
            frame: scale(self.frame, to, from),
            heard: scale(self.heard, to, from),
            ..self
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Silence {
    Idle,
    Waiting,
    End,
}

#[derive(Clone, Copy)]
enum What {
    Music(Run, u64),
    Silence(Silence),
}

#[derive(Default)]
pub(super) struct Clock {
    marks: VecDeque<(u64, What)>,
    pub cursor: Option<Cursor>,
    pub given: u64,
    pub(super) seen: u64,
    anchor: u64,
    ahead: u64,
    at: u64,
    silence: Option<Silence>,
    // The producer can already be on the next song while the listener's cursor is still behind.
    written_token: Option<PlayToken>,
    last_underrun: Option<u64>,
    resume_at: u64,
    pub waiting: bool,
    tap_from: Option<u64>,
}

impl Clock {
    pub fn reset(&mut self, cursor: Option<Cursor>, rate: u32, tap: &Tap) {
        let waiting = self.waiting && self.cursor.map(|c| c.token) == cursor.map(|c| c.token);
        let mut marks = std::mem::take(&mut self.marks);
        marks.clear();
        // A 200 ms output queue can straddle 400 one-millisecond loops at double speed,
        // with additional splits where a device block or stretch quantum ends.
        marks.reserve(1_024);
        *self = Self {
            cursor,
            waiting,
            marks,
            ..Self::default()
        };
        tap.publish(rate, 0, 0);
    }

    pub fn anchor(&mut self, now: u64, ahead: usize) {
        self.anchor = self.given;
        self.at = now;
        self.ahead = ahead as u64;
    }

    pub fn music(&mut self, run: Run, lead_in: u64) {
        if self.written_token != Some(run.track.token) {
            self.written_token = Some(run.track.token);
            self.last_underrun = None;
            self.resume_at = 0;
        }
        self.silence = None;
        self.marks.push_back((self.given, What::Music(run, lead_in)));
        self.given += run.len as u64;
    }

    /// Only a music-to-wait transition counts. Device frames measure the gap the listener
    /// hears, even when the producer fills several blocks in one turn or playback is sped up.
    pub fn underrun(&mut self, token: PlayToken, rate: u32) {
        if self.silence.is_some() || self.written_token != Some(token) {
            return;
        }
        let second = u64::from(rate);
        if self.last_underrun.is_some_and(|at| self.given - at <= second) {
            self.resume_at = self.given + 5 * second;
            self.last_underrun = None;
        } else {
            self.last_underrun = Some(self.given);
        }
    }

    pub fn recovery_frames(&self, token: PlayToken, limit: usize) -> usize {
        if self.written_token != Some(token) {
            return 0;
        }
        self.resume_at.saturating_sub(self.given).min(limit as u64) as usize
    }

    pub fn silence(&mut self, why: Silence, frames: usize) {
        if self.silence != Some(why) {
            self.marks.push_back((self.given, What::Silence(why)));
            self.silence = Some(why);
        }
        self.given += frames as u64;
    }

    pub fn sync(&mut self, now: u64, rate: u32, tap: &Tap) -> Vec<AudioEvent> {
        let elapsed = now.saturating_sub(self.at).saturating_mul(u64::from(rate)) / 1_000;
        let heard = self
            .anchor
            .saturating_add(elapsed)
            .saturating_sub(self.ahead)
            .min(self.given)
            .max(self.seen);
        let mut events = Vec::new();
        while let Some(&(start, what)) = self.marks.front() {
            if start > heard {
                break;
            }
            let Some(mut cursor) = self.cursor else {
                self.marks.clear();
                break;
            };
            let waiting = matches!(what, What::Silence(Silence::Waiting));
            if waiting != self.waiting {
                events.push(AudioEvent::Waiting {
                    token: cursor.token,
                    on: waiting,
                });
                self.waiting = waiting;
            }
            match what {
                What::Music(run, lead_in) => {
                    self.tap_from.get_or_insert(start);
                    if cursor.token != run.track.token {
                        events.push(AudioEvent::Advanced {
                            from: cursor.token,
                            to: run.track.token,
                            heard_ms: ms(cursor.heard, rate),
                        });
                        cursor = Cursor {
                            token: run.track.token,
                            seq: 0,
                            frame: run.first,
                            // At the midpoint, the incoming song has already played half the fade.
                            heard: lead_in,
                        };
                    }
                    let count = (heard - start).min(run.len as u64);
                    let previous = self.seen.saturating_sub(start).min(count);
                    cursor.frame = run.first + run.offset(count);
                    cursor.heard += run.offset(count) - run.offset(previous);
                    self.cursor = Some(cursor);
                    if count < run.len as u64 {
                        break;
                    }
                }
                What::Silence(why) => {
                    self.tap_from = None;
                    if why == Silence::End {
                        events.push(AudioEvent::Ended {
                            token: cursor.token,
                            heard_ms: ms(cursor.heard, rate),
                        });
                        self.cursor = None;
                    }
                }
            }
            self.marks.pop_front();
        }
        self.seen = heard;
        tap.publish(
            rate,
            heard,
            self.tap_from.map_or(0, |start| heard.saturating_sub(start)),
        );
        events
    }
}

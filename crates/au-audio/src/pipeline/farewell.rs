//! Keep the unheard music when a manual skip discards the device queue.

use std::collections::VecDeque;
use std::f32::consts::FRAC_PI_2;

use au_contracts::audio::{DspSettings, PlayToken};
use au_dsp::chain::{Block, Chain};

use super::{Mode, Pipeline, frames};
use crate::output::StreamInfo;

#[derive(Default)]
pub(super) struct History {
    pcm: VecDeque<f32>,
    end: u64,
    token: Option<PlayToken>,
}

impl History {
    pub(super) fn clear(&mut self) {
        self.pcm.clear();
        self.token = None;
    }

    pub(super) fn configure(&mut self, settings: &DspSettings, rate: u32) {
        if settings.crossfade_on_skip && settings.crossfade_ms > 0 {
            // The device can hold 200 ms, plus the block being written.
            let samples = frames(250, rate) as usize * 2;
            self.pcm.reserve(samples.saturating_sub(self.pcm.len()));
        } else {
            *self = Self::default();
        }
    }

    pub(super) fn remember(&mut self, token: PlayToken, start: u64, samples: &[f32]) {
        let capacity = self.pcm.capacity();
        if capacity == 0 {
            return;
        }
        if self.token != Some(token) || self.end != start {
            self.pcm.clear();
        }
        self.token = Some(token);
        self.end = start + (samples.len() / 2) as u64;
        let keep = capacity.saturating_sub(samples.len());
        self.pcm.drain(..self.pcm.len().saturating_sub(keep));
        let first = samples.len().saturating_sub(capacity);
        self.pcm.extend(&samples[first..]);
    }
}

#[derive(Default)]
pub(super) struct Farewell {
    pcm: Vec<f32>,
    /// The frame that plays when the clock stands at 0.
    base: u64,
    /// The frame right after everything that was given before the jump. How much of that the device has taken
    /// already is only known when the jump is made.
    given: Option<u64>,
    /// Frames of the new song so far. Its rise is over at `length`.
    rise: usize,
    length: usize,
}

/// The rise of the new song at this frame.
fn rising(frame: usize, length: usize) -> f32 {
    if frame + 1 >= length {
        return 1.0;
    }
    (FRAC_PI_2 * frame as f32 / (length - 1) as f32).sin()
}

impl Farewell {
    /// What was given since the last jump may be dropped and has to come again, unless the listener did something
    /// else than open the new song. Then it ends here, and the device blends the cut.
    pub(super) fn reset(&mut self, given: u64, opening: bool) {
        if opening {
            self.given = Some(self.given.unwrap_or(self.base) + given);
        } else {
            *self = Self::default();
        }
    }

    /// Go on right behind what the device has taken, with `queued` frames dropped by this jump.
    pub(super) fn settle(&mut self, queued: usize) {
        if let Some(given) = self.given.take() {
            self.base = given.saturating_sub(queued as u64);
        }
    }

    pub(super) fn recycle(&mut self, heard: u64) {
        if !self.audible(heard) && self.pcm.capacity() != 0 {
            self.pcm = Vec::new();
        }
    }

    pub(super) fn fade_in(&mut self, samples: &mut [f32], incoming: &mut [f32]) {
        if self.length == 0 {
            return;
        }
        let made = samples.len() / 2;
        let n = self.length.saturating_sub(self.rise).min(made);
        for input in [samples, incoming] {
            for (i, frame) in input.as_chunks_mut::<2>().0.iter_mut().take(n).enumerate() {
                let gain = rising(self.rise + i, self.length);
                frame[0] *= gain;
                frame[1] *= gain;
            }
        }
        // It goes on counting: a second skip looks back at what the device has not played yet.
        self.rise += made;
    }

    pub(super) fn audible(&self, at: u64) -> bool {
        let at = if self.given.is_some() {
            self.base
        } else {
            self.base + at
        };
        at < (self.pcm.len() / 2) as u64
    }

    pub(super) fn add(&self, at: u64, samples: &mut [f32]) {
        let first = (self.base + at) as usize * 2;
        for (sample, old) in samples.iter_mut().zip(self.pcm.iter().skip(first)) {
            *sample += old;
        }
    }
}

impl Pipeline {
    pub fn clear(&mut self, info: StreamInfo, skip: bool) {
        let enabled = skip && !self.clock.waiting && self.settings.crossfade_on_skip && self.settings.crossfade_ms > 0;
        let farewell = enabled.then(|| {
            self.capture().unwrap_or_else(|| {
                // The song that is left never began. The one before it goes on fading.
                let mut last = std::mem::take(&mut self.farewell);
                last.reset(self.clock.given, true);
                last
            })
        });
        self.reset(info, None, Mode::Idle, None, None);
        self.farewell = farewell.unwrap_or_default();
    }

    pub fn interrupt_opening(&mut self) {
        if self.fading_out() || self.farewell.rise < self.farewell.length {
            self.clear(self.info, false);
        }
    }

    pub fn discard_farewell(&mut self) {
        self.farewell = Farewell::default();
    }

    pub fn fading_out(&self) -> bool {
        self.farewell.audible(self.clock.seen)
    }

    fn capture(&mut self) -> Option<Farewell> {
        let input = self.current.as_ref()?;
        let track = input.track;
        let rate = self.info.sample_rate_hz;
        let limit = frames(self.settings.crossfade_ms.min(4_000), rate) as usize * 2;
        let mut pcm = Vec::with_capacity(limit);
        let given = self.clock.given;
        let mut start = given;
        if self.history.token == Some(track.token) {
            let unheard = self.history.end.saturating_sub(self.clock.seen) as usize * 2;
            let first = self.history.pcm.len().saturating_sub(unheard);
            start = self.history.end - ((self.history.pcm.len() - first) / 2) as u64;
            pcm.extend(self.history.pcm.iter().skip(first).take(limit));
        }
        // Drain only decoded packets. Never follow a gapless join into the preload.
        self.next = None;
        while pcm.len() < limit && self.pump().is_ok() {
            let Some((samples, run)) = self.stretch.front() else {
                break;
            };
            if run.track.token != track.token {
                break;
            }
            let n = samples.len().min(limit - pcm.len());
            pcm.extend_from_slice(&samples[..n]);
            self.stretch.consume(n / 2);
        }
        let length = pcm.len() / 2;
        if length < 2 {
            return None;
        }

        // Bake in the old track's gain and EQ. The live master volume and limiter cover both songs.
        let mut chain = Chain::new(&self.settings, rate, 2);
        chain.set_track(track.gain, track.same_album);
        for part in pcm.chunks_mut(self.scratch.len()) {
            let samples = &mut self.scratch[..part.len()];
            samples.copy_from_slice(part);
            chain.process_with(
                Block {
                    samples,
                    channels: 2,
                    sample_rate: rate,
                },
                |block| part.copy_from_slice(block.samples),
            );
        }
        // After a quick second skip this song has only begun to rise, and the one before it still sounds.
        let last = &self.farewell;
        let risen = rising(last.rise.saturating_sub((given - start) as usize), last.length);
        for (i, frame) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let gain = (FRAC_PI_2 * i as f32 / (length - 1) as f32).cos();
            let before = &last.pcm[last.pcm.len().min((last.base + start) as usize * 2 + i * 2)..];
            for (sample, before) in frame.iter_mut().zip(before.iter().chain(&[0.0; 2])) {
                *sample = (*sample * risen + before) * gain;
            }
        }
        Some(Farewell {
            pcm,
            base: 0,
            given: Some(last.given.map_or(given - start, |end| end - last.base)),
            rise: 0,
            length,
        })
    }
}

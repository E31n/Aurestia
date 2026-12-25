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
    rise: usize,
    length: usize,
}

impl Farewell {
    pub(super) fn reset(&mut self, heard: u64, rate: u32, opening: bool) {
        // The first packets replace any unheard output made while opening the new song.
        let skip = heard.min((self.pcm.len() / 2) as u64) as usize;
        self.pcm.drain(..skip * 2);
        if !opening {
            self.rise = self.length;
            self.pcm.truncate(frames(5, rate) as usize * 2);
            let n = self.pcm.len() / 2;
            for (i, frame) in self.pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let gain = (n - i - 1) as f32 / n as f32;
                frame[0] *= gain;
                frame[1] *= gain;
            }
        }
    }

    pub(super) fn recycle(&mut self, heard: u64) {
        if heard >= (self.pcm.len() / 2) as u64 && self.pcm.capacity() != 0 {
            self.pcm = Vec::new();
        }
    }

    pub(super) fn fade_in(&mut self, samples: &mut [f32], incoming: &mut [f32]) {
        let n = (self.length - self.rise).min(samples.len() / 2);
        if n == 0 {
            return;
        }
        for input in [samples, incoming] {
            for (i, frame) in input.as_chunks_mut::<2>().0.iter_mut().take(n).enumerate() {
                let gain = (FRAC_PI_2 * (self.rise + i) as f32 / (self.length - 1) as f32).sin();
                frame[0] *= gain;
                frame[1] *= gain;
            }
        }
        self.rise += n;
    }

    pub(super) fn audible(&self, at: u64) -> bool {
        at < (self.pcm.len() / 2) as u64
    }

    pub(super) fn add(&self, at: u64, samples: &mut [f32]) {
        if self.audible(at) {
            for (sample, old) in samples.iter_mut().zip(&self.pcm[at as usize * 2..]) {
                *sample += old;
            }
        }
    }
}

impl Pipeline {
    pub fn clear(&mut self, info: StreamInfo, skip: bool) {
        let enabled = skip && self.settings.crossfade_on_skip && self.settings.crossfade_ms > 0;
        let farewell = enabled.then(|| self.capture());
        self.reset(info, None, Mode::Idle, None, None);
        if let Some(farewell) = farewell.filter(|fade| fade.length != 0) {
            self.farewell = farewell;
        }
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

    fn capture(&mut self) -> Farewell {
        let Some(input) = &self.current else {
            return Farewell::default();
        };
        let track = input.track;
        let rate = self.info.sample_rate_hz;
        let limit = frames(self.settings.crossfade_ms.min(4_000), rate) as usize * 2;
        let mut pcm = Vec::with_capacity(limit);
        if self.history.token == Some(track.token) {
            let unheard = self.history.end.saturating_sub(self.clock.seen) as usize * 2;
            let first = self.history.pcm.len().saturating_sub(unheard);
            pcm.extend(self.history.pcm.iter().skip(first).take(limit));
        }
        // Drain only decoded packets. Never follow a gapless join into the preload.
        self.next = None;
        while pcm.len() < limit && self.pump().is_ok() {
            let Some((samples, run)) = self.stretch.front() else { break };
            if run.track.token != track.token {
                break;
            }
            let n = samples.len().min(limit - pcm.len());
            pcm.extend_from_slice(&samples[..n]);
            self.stretch.consume(n / 2);
        }
        let length = pcm.len() / 2;
        if length < 2 {
            return Farewell::default();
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
        for (i, frame) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let gain = (FRAC_PI_2 * i as f32 / (length - 1) as f32).cos();
            frame[0] *= gain;
            frame[1] *= gain;
        }
        Farewell {
            pcm,
            rise: 0,
            length,
        }
    }
}

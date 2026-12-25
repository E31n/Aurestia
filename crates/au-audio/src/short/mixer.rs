//! The sink can already hold 200 ms of music (400 ms in the browser).
//! Keep that music just before app volume and limiting. When a sound arrives
//! we can replace the unheard tail with the same frames plus the new voices,
//! without rewinding a decoder, running the music effects twice or touching the tap.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use au_contracts::audio::DspSettings;
use au_dsp::chain::{Block, Chain};

use super::Sound;

const VOICES: usize = 8;

struct Voice {
    sound: Sound,
    // In source frames. Negative positions wait for the sink's 5 ms splice.
    position: f64,
}

impl Voice {
    fn step(&self, rate: u32) -> f64 {
        f64::from(self.sound.clip.rate) / f64::from(rate.max(1))
    }

    fn add(&mut self, samples: &mut [f32], rate: u32) {
        let step = self.step(rate);
        let source = &self.sound.clip.frames;
        let frames = samples.as_chunks_mut::<2>().0;
        for (index, frame) in frames.iter_mut().enumerate() {
            let pos = self.position + index as f64 * step;
            if pos < 0.0 {
                continue;
            }
            let at = pos as usize;
            let Some(a) = source.get(at) else { break };
            let b = source.get(at + 1).unwrap_or(a);
            let t = (pos - at as f64) as f32;
            for channel in 0..2 {
                frame[channel] += (a[channel] + (b[channel] - a[channel]) * t) * self.sound.volume;
            }
        }
        self.position += frames.len() as f64 * step;
    }
}

pub(crate) struct Mixer {
    busy: Arc<AtomicBool>,
    pending: VecDeque<Sound>,
    voices: VecDeque<Voice>,
    rate: u32,
    dry: VecDeque<[f32; 2]>,
    replay: usize,
    tail: Chain,
}

impl Mixer {
    pub(super) fn new(busy: Arc<AtomicBool>) -> Self {
        let rate = 48_000;
        Self {
            busy,
            pending: VecDeque::with_capacity(VOICES),
            voices: VecDeque::with_capacity(VOICES),
            rate,
            dry: VecDeque::with_capacity(rate as usize / 2),
            replay: 0,
            tail: Chain::new(&DspSettings::default(), rate, 2),
        }
    }

    // Called from control, never from the device. The tail has just the same
    // volume and limiter as the main chain, with no track or ambient layers.
    pub fn configure(&mut self, settings: &DspSettings, rate: u32) {
        if self.rate != rate {
            self.rate = rate;
            self.dry = VecDeque::with_capacity(rate as usize / 2);
            self.tail = Chain::new(settings, rate, 2);
        } else {
            self.tail.update(settings);
        }
    }

    pub fn reset(&mut self) {
        self.dry.clear();
        self.replay = 0;
        self.tail.reset();
    }

    pub fn start(&mut self, sound: Sound) {
        self.pending.retain(|s| s.clip.path != sound.clip.path);
        if self.pending.len() == VOICES {
            self.pending.pop_front();
        }
        self.pending.push_back(sound);
        self.busy.store(true, Ordering::Release);
    }

    pub fn stop(&mut self) {
        self.pending.clear();
        self.voices.clear();
        self.busy.store(false, Ordering::Release);
    }

    /// Returns whether to splice, and how many frames separate the music
    /// clock's write position from the listener, including any replay left.
    pub fn begin(&mut self, jump: bool, ahead: usize) -> (bool, usize) {
        let rate = self.rate;
        let replace = !self.pending.is_empty();
        let queued = super::QUEUED.get().unwrap_or(ahead);
        let rewind = if jump {
            queued
        } else {
            queued.min(self.dry.len().saturating_sub(self.replay))
        };
        let clock_ahead = if jump { 0 } else { ahead.saturating_add(self.replay) };
        self.voices.retain_mut(|voice| {
            let step = voice.step(rate);
            let heard = voice.position - ahead as f64 * step;
            if jump || replace {
                voice.position -= rewind as f64 * step;
            }
            heard < voice.sound.clip.frames.len() as f64
        });
        if replace && !jump {
            self.replay += rewind;
            self.tail.reset();
        }
        while let Some(sound) = self.pending.pop_front() {
            self.voices.retain(|v| v.sound.clip.path != sound.clip.path);
            if self.voices.len() == VOICES {
                self.voices.pop_front();
            }
            let mut voice = Voice { sound, position: 0.0 };
            if queued > 0 {
                voice.position = -(rate as f64 / 200.0).ceil() * voice.step(rate);
            }
            self.voices.push_back(voice);
        }
        // A fully rendered click may still be waiting in the device ring.
        if self.voices.is_empty() {
            self.busy.store(false, Ordering::Release);
        }
        let splice = jump || (replace && rewind > 0);
        (splice, clock_ahead)
    }

    fn remember(&mut self, samples: &[f32]) {
        for frame in samples.as_chunks::<2>().0 {
            if self.dry.len() == self.dry.capacity() {
                self.dry.pop_front();
            }
            self.dry.push_back(*frame);
        }
    }

    pub fn mix(&mut self, block: Block<'_>) {
        self.remember(block.samples);
        for voice in &mut self.voices {
            voice.add(block.samples, self.rate);
        }
    }

    /// The idle path must never turn the music's ambient layers back on.
    pub fn silence(&mut self, samples: &mut [f32]) {
        samples.fill(0.0);
        self.remember(samples);
        if !self.voices.is_empty() {
            self.finish(samples);
        }
    }

    pub fn replay(&mut self, samples: &mut [f32]) -> usize {
        let count = self.replay.min(samples.len() / 2);
        if count > 0 {
            let start = self.dry.len() - self.replay;
            let out = &mut samples[..count * 2];
            for (slot, frame) in out.as_chunks_mut::<2>().0.iter_mut().zip(self.dry.range(start..)) {
                *slot = *frame;
            }
            self.replay -= count;
            self.finish(out);
        }
        count
    }

    fn finish(&mut self, samples: &mut [f32]) {
        for voice in &mut self.voices {
            voice.add(samples, self.rate);
        }
        self.tail.process(Block {
            samples,
            channels: 2,
            sample_rate: self.rate,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::{Ask, Place, Render, StreamInfo};
    use crate::short::{Clip, render_queued};

    #[test]
    fn only_frames_still_in_the_ring_are_replaced() {
        let mut mixer = Mixer::new(Arc::default());
        mixer.remember(&[0.1; 20]);
        mixer.start(Sound {
            clip: Arc::new(Clip {
                path: "click".into(),
                rate: 48_000,
                frames: vec![[0.2; 2]],
            }),
            volume: 1.0,
        });
        let mut render: Render = Box::new(move |ask| {
            assert_eq!(mixer.begin(false, ask.ahead), (true, 10));
            assert_eq!(mixer.replay(ask.samples), 8);
            Place::Now
        });
        let ask = Ask {
            samples: &mut [0.0; 20],
            info: StreamInfo {
                sample_rate_hz: 48_000,
                channels: 2,
            },
            ahead: 10,
        };
        assert_eq!(render_queued(&mut render, 8, ask), Place::Now);
    }
}

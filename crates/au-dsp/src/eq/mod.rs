//! Ten-band equaliser. The node owns all delay lines and works in short, fixed-size blocks.

mod filter;
mod import;
mod presets;

use au_contracts::audio::DspSettings;

pub use self::filter::response;
use self::filter::{FRAMES, Filter, History, Stereo};
pub use self::import::{EqImport, parse_autoeq, parse_autoeq_report};
pub use self::presets::{Headphone, HeadphoneIndex, builtin_presets};
use crate::chain::{Block, Node};

// The player renders stereo. Reserve enough pairs for up to 32 discrete channels without heap storage.
const PAIRS: usize = 16;

#[derive(Debug, Default)]
pub struct EqNode {
    rate: u32,
    channels: usize,
    started: bool,
    filters: [Filter; 2],
    history: [[History; PAIRS]; 2],
    current: usize,
    remaining: usize,
    requested: Filter,
}

impl EqNode {
    pub fn new() -> Self {
        Self::default()
    }

    fn ramp_frames(&self) -> usize {
        self.rate.div_ceil(50).max(1) as usize
    }

    fn begin_change(&mut self) {
        let old = self.current;
        let new = 1 - old;
        if self.filters[old] == self.requested {
            return;
        }
        self.filters[new] = self.requested;
        for pair in 0..self.channels.div_ceil(2).min(PAIRS) {
            let mut history = self.history[old][pair];
            history.retune(&self.filters[old], &self.requested);
            self.history[new][pair] = history;
        }
        self.remaining = self.ramp_frames();
    }

    fn render(&mut self, samples: &mut [f32], frames: usize) {
        let active = self.current;
        let mut input = [[0.0; 2]; FRAMES];
        let mut next = [[0.0; 2]; FRAMES];
        let total = self.ramp_frames();
        for pair in 0..self.channels.div_ceil(2) {
            let offset = pair * 2;
            let lanes = (self.channels - offset).min(2);
            let block = &mut input[..frames];
            for (src, dst) in samples.chunks_exact(self.channels).zip(block.iter_mut()) {
                dst[0] = widen(src[offset]);
                dst[1] = if lanes == 2 { widen(src[offset + 1]) } else { 0.0 };
            }
            if self.remaining > 0 {
                let target = &mut next[..frames];
                target.copy_from_slice(block);
                self.filters[1 - active].render(&mut self.history[1 - active][pair], target);
            }
            self.filters[active].render(&mut self.history[active][pair], block);
            if self.remaining > 0 {
                blend(block, &next[..frames], total - self.remaining, total);
            }
            for (dst, src) in samples.chunks_exact_mut(self.channels).zip(block) {
                dst[offset] = narrow(src[0]);
                if lanes == 2 {
                    dst[offset + 1] = narrow(src[1]);
                }
            }
        }
    }
}

fn widen(sample: f32) -> f64 {
    if sample.is_normal() { f64::from(sample) } else { 0.0 }
}

fn narrow(sample: f64) -> f32 {
    if sample.abs() >= f64::from(f32::MIN_POSITIVE) {
        sample.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
    } else {
        0.0
    }
}

fn blend(old: &mut [Stereo], new: &[Stereo], elapsed: usize, total: usize) {
    for (i, (a, b)) in old.iter_mut().zip(new).enumerate() {
        let mix = (elapsed + i + 1) as f64 / total as f64;
        for lane in 0..2 {
            a[lane] += mix * (b[lane] - a[lane]);
        }
    }
}

impl Node for EqNode {
    fn configure(&mut self, dsp: &DspSettings, sample_rate: u32, channels: usize) {
        let requested = Filter::new(dsp.eq.as_ref(), sample_rate);
        if !self.started || sample_rate != self.rate || channels != self.channels {
            self.rate = sample_rate;
            self.channels = channels;
            self.requested = requested;
            self.reset();
        } else if self.requested != requested {
            // Rapid drags keep only the latest pending change. Never interrupt an audible fade or retune
            // moving poles in place, both of which can cause a jump with high-Q bands.
            self.requested = requested;
            if self.remaining == 0 {
                self.begin_change();
            }
        }
    }

    fn process(&mut self, block: Block<'_>) {
        if block.channels != self.channels
            || block.sample_rate != self.rate
            || !(1..=2 * PAIRS).contains(&self.channels)
        {
            return;
        }
        let mut samples = block.samples;
        while samples.len() >= self.channels {
            self.started = true;
            let mut frames = FRAMES.min(samples.len() / self.channels);
            if self.remaining > 0 {
                frames = frames.min(self.remaining);
            } else if self.filters[self.current].flat() {
                return;
            }
            let (chunk, rest) = samples.split_at_mut(frames * self.channels);
            self.render(chunk, frames);
            samples = rest;
            if self.remaining > 0 {
                self.remaining -= frames;
                if self.remaining == 0 {
                    self.current = 1 - self.current;
                    self.begin_change();
                }
            }
        }
    }

    fn reset(&mut self) {
        self.started = false;
        self.remaining = 0;
        self.filters[self.current] = self.requested;
        self.history[self.current].fill(History::default());
    }
}

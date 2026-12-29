//! Keeps the output below the ceiling.

/// -1 dBFS rounded to `f32`: 10^(-1/20) = 0.891250938...
pub(crate) const CEILING: f32 = 0.891_250_9;

#[derive(Clone, Copy, Default)]
struct Peak {
    index: usize,
    gain: f32,
}

pub(crate) struct Limiter {
    lookahead: usize,
    attack_step: f32,
    release_step: f32,
    gain: f32,
    pending: Vec<Peak>,
    head: usize,
    len: usize,
}

impl Limiter {
    pub(crate) fn new(sample_rate: u32) -> Self {
        // The next 2 ms of the block steer the attack. The audio itself is never delayed, so a signal below the
        // ceiling stays bit-identical; a peak in the first lookahead frames of a block clamps its first frame at once.
        let lookahead = ((u64::from(sample_rate) * 2).div_ceil(1000) as usize).max(1);
        let release = ((u64::from(sample_rate) / 10) as usize).max(1);
        Self {
            lookahead,
            attack_step: 1.0 / (lookahead as f32),
            release_step: 1.0 / (release as f32),
            gain: 1.0,
            pending: vec![Peak::default(); lookahead + 2],
            head: 0,
            len: 0,
        }
    }

    pub(crate) fn current(&self) -> f32 {
        self.gain
    }

    pub(crate) fn reset(&mut self) {
        self.gain = 1.0;
        self.head = 0;
        self.len = 0;
    }

    pub(crate) fn process(&mut self, samples: &mut [f32], channels: usize) {
        if samples.is_empty() || channels == 0 {
            return;
        }
        // An invalid sample in an overlay must neither reach the device nor drive the linked gain to zero.
        let mut peak = 0.0_f32;
        for sample in samples.iter_mut() {
            if !sample.is_finite() {
                *sample = 0.0;
            }
            peak = peak.max(sample.abs());
        }
        if self.gain >= 1.0 && peak <= CEILING {
            return;
        }

        let frames = samples.len() / channels;
        if frames == 0 {
            for sample in samples {
                *sample = (*sample * self.gain).clamp(-CEILING, CEILING);
            }
            return;
        }

        self.clear();
        let prefill_end = self.lookahead.min(frames - 1);
        for index in 0..=prefill_end {
            let required = required_gain(samples, index * channels, channels);
            self.push_min(index, required);
        }

        for frame in 0..frames {
            let start = frame * channels;
            let required = required_gain(samples, start, channels);
            let target = if self.len > 0 { self.front().gain } else { 1.0 };
            if target < self.gain {
                let attacked = (self.gain - self.attack_step).max(target);
                self.gain = if attacked > required { required } else { attacked };
            } else {
                self.gain = (self.gain + self.release_step).min(target);
            }
            let gain = self.gain;
            for sample in &mut samples[start..start + channels] {
                *sample = (*sample * gain).clamp(-CEILING, CEILING);
            }

            while self.len > 0 && self.front().index <= frame {
                self.pop_front();
            }
            let next = frame + self.lookahead + 1;
            if next < frames {
                let next_required = required_gain(samples, next * channels, channels);
                self.push_min(next, next_required);
            }
        }

        let used = frames * channels;
        if used < samples.len() {
            for sample in &mut samples[used..] {
                *sample = (*sample * self.gain).clamp(-CEILING, CEILING);
            }
        }
    }

    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    fn front(&self) -> Peak {
        self.pending[self.head]
    }

    fn back(&self) -> Peak {
        self.pending[(self.head + self.len - 1) % self.pending.len()]
    }

    fn pop_front(&mut self) {
        self.head = (self.head + 1) % self.pending.len();
        self.len -= 1;
    }

    fn pop_back(&mut self) {
        self.len -= 1;
    }

    fn push(&mut self, peak: Peak) {
        let capacity = self.pending.len();
        let slot = (self.head + self.len) % capacity;
        self.pending[slot] = peak;
        self.len += 1;
    }

    fn push_min(&mut self, index: usize, gain: f32) {
        while self.len > 0 && self.back().gain >= gain {
            self.pop_back();
        }
        self.push(Peak { index, gain });
    }
}

fn required_gain(samples: &[f32], start: usize, channels: usize) -> f32 {
    let mut peak = 0.0_f32;
    for &sample in &samples[start..start + channels] {
        let magnitude = sample.abs();
        if magnitude > peak {
            peak = magnitude;
        }
    }
    if peak <= CEILING { 1.0 } else { CEILING / peak }
}

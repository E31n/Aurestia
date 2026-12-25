//! A two-input envelope. Its position advances once per frame, independently of block boundaries.

use std::f32::consts::FRAC_PI_2;

#[derive(Clone, Copy, Debug, Default)]
pub enum Curve {
    #[default]
    EqualPower,
    Linear,
}

#[derive(Debug, Default)]
pub struct XfadeMixer {
    curve: Curve,
    length: usize,
    position: usize,
}

impl XfadeMixer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start(&mut self, frames: usize, curve: Curve) {
        self.curve = curve;
        self.length = frames;
        self.position = 0;
    }

    pub fn reset(&mut self) {
        self.position = 0;
        self.length = 0;
    }

    pub fn remaining(&self) -> usize {
        self.length - self.position
    }

    /// Resume the same envelope after discarding already audible samples.
    pub fn seek(&mut self, frame: usize) {
        self.position = frame.min(self.length);
    }

    /// Mix the common prefix of two interleaved blocks, leaving any frames beyond the overlap alone.
    pub fn mix(&mut self, outgoing: &mut [f32], incoming: &[f32], channels: usize) {
        if channels == 0 || self.remaining() == 0 {
            return;
        }
        let last = self.length - 1;
        let pairs = outgoing.chunks_exact_mut(channels).zip(incoming.chunks_exact(channels));
        for (out, next) in pairs.take(self.remaining()) {
            if self.position == last {
                out.copy_from_slice(next);
            } else if self.position != 0 {
                let t = self.position as f32 / last as f32;
                let (b, a) = match self.curve {
                    Curve::EqualPower => (t * FRAC_PI_2).sin_cos(),
                    Curve::Linear => (t, 1.0 - t),
                };
                for (sample, &other) in out.iter_mut().zip(next) {
                    *sample = *sample * a + other * b;
                }
            }
            self.position += 1;
        }
    }
}

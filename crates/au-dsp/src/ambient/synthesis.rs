//! Small filters and transient generators shared by the sound models.

use std::f32::consts::TAU;

pub(super) struct Random(pub u64);

impl Random {
    fn bits(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * ((self.bits() >> 40) as f32 / 16_777_216.0)
    }

    pub fn seconds(&mut self, rate: f32, low: f32, high: f32) -> u32 {
        (self.between(low, high) * rate).round().max(1.0) as u32
    }

    // Two independent uniform variates with unit variance from one xorshift step.
    pub fn noise(&mut self) -> [f32; 2] {
        let bits = self.bits();
        let scale = 3.0_f32.sqrt() / 2_147_483_648.0;
        [(bits as i32) as f32 * scale, ((bits >> 32) as i32) as f32 * scale]
    }
}

/// Low-pass the excitation, then subtract a slower copy to roll off the lowest octave.
/// The two sections use separate state even for very close poles at high device rates.
pub(super) struct Band {
    fast: f32,
    slow: f32,
    scale: f32,
    low: [f32; 2],
    dc: [f32; 2],
}

impl Band {
    pub fn new(rate: f32, bottom: f32, top: f32, rms: f32) -> Self {
        let p = (-TAU * top / rate).exp();
        let q = (-TAU * bottom / rate).exp();
        // Variance for unit white input, including the covariance of both low passes.
        let variance = (1.0 - p) / (1.0 + p) * 2.0 * q * q * (1.0 - p) / ((1.0 + q) * (1.0 - p * q));
        Self {
            fast: 1.0 - p,
            slow: 1.0 - q,
            scale: rms / variance.sqrt(),
            low: [0.0; 2],
            dc: [0.0; 2],
        }
    }

    pub fn next(&mut self, random: &mut Random) -> [f32; 2] {
        let [a, b] = random.noise();
        self.low[0] += self.fast * (a - self.low[0]);
        self.low[1] += self.fast * (b - self.low[1]);
        self.dc[0] += self.slow * (self.low[0] - self.dc[0]);
        self.dc[1] += self.slow * (self.low[1] - self.dc[1]);
        let mid = (self.low[0] - self.dc[0]) * (0.92 * self.scale);
        let side = (self.low[1] - self.dc[1]) * (0.392 * self.scale);
        [mid + side, mid - side]
    }
}

/// A rotating complex pole. Excitation enters the real axis, so a strike starts at a zero crossing.
#[derive(Clone, Copy, Default)]
pub(super) struct Ring {
    re: f32,
    im: f32,
    cos: f32,
    sin: f32,
}

impl Ring {
    pub fn tune(&mut self, rate: f32, hz: f32, decay: f32) {
        let (sin, cos) = (TAU * (hz / rate).min(0.45)).sin_cos();
        let radius = (-1.0 / (rate * decay)).exp();
        self.cos = cos * radius;
        self.sin = sin * radius;
    }

    pub fn strike(&mut self, amplitude: f32) {
        self.re += amplitude;
    }

    pub fn next(&mut self) -> f32 {
        let re = self.cos * self.re - self.sin * self.im;
        self.im = self.sin * self.re + self.cos * self.im;
        self.re = re;
        self.im
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Strike {
    ring: Ring,
    pan: f32,
    left: u32,
}

impl Strike {
    pub fn start(&mut self, rate: f32, hz: f32, decay: f32, amplitude: f32, pan: f32) {
        self.ring = Ring::default();
        self.ring.tune(rate, hz, decay);
        self.ring.strike(amplitude);
        self.pan = pan;
        self.left = (rate * decay * 8.0) as u32;
    }

    pub fn add(&mut self, out: &mut [f32; 2]) {
        if self.left > 0 {
            self.left -= 1;
            pan(out, self.ring.next(), self.pan);
        }
    }
}

pub(super) fn pan(out: &mut [f32; 2], x: f32, position: f32) {
    out[0] += x * (1.0 - position);
    out[1] += x * (1.0 + position);
}

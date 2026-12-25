use std::f32::consts::TAU;

use super::Sound;
use super::synthesis::{Band, Random, Strike, pan};

pub(super) struct Brown {
    walk: Band,
    correction: [f32; 2],
}

impl Sound for Brown {
    fn new(rate: f32) -> Self {
        Self {
            walk: Band::new(rate, 8.0, 24.0, 0.031_62),
            correction: [0.0; 2],
        }
    }

    fn next(&mut self, _rate: f32, random: &mut Random) -> [f32; 2] {
        let mut pair = self.walk.next(random);
        // The discrete integrator falls as 1/sin(w/2). Approximate sinc(w/2)
        // with a unity-DC pole/zero pair to keep -6 dB/octave up to the top octave.
        for (x, memory) in pair.iter_mut().zip(&mut self.correction) {
            let y = 0.865 * *x + *memory;
            *memory = 0.350 * *x - 0.215 * y;
            *x = y;
        }
        pair
    }
}

/// A short noise transient with a different position and decay for each grain.
#[derive(Default)]
struct Crackle {
    level: f32,
    decay: f32,
    position: f32,
}

impl Crackle {
    fn start(&mut self, rate: f32, time: f32, amplitude: f32, random: &mut Random) {
        self.level = amplitude;
        self.decay = (-1.0 / (rate * time)).exp();
        self.position = random.between(-0.32, 0.32);
    }

    fn add(&mut self, out: &mut [f32; 2], random: &mut Random) {
        if self.level > 0.00001 {
            let x = random.between(-1.0, 1.0) * self.level;
            pan(out, x, self.position);
            self.level *= self.decay;
        }
    }
}

pub(super) struct Fire {
    coals: Band,
    flame: Band,
    ember: Crackle,
    pop: Strike,
    sparks: u32,
    wait: u32,
}

impl Sound for Fire {
    fn new(rate: f32) -> Self {
        Self {
            coals: Band::new(rate, 36.0, 210.0, 0.017),
            flame: Band::new(rate, 410.0, 2_000.0, 0.007),
            ember: Crackle::default(),
            pop: Strike::default(),
            sparks: 0,
            wait: 0,
        }
    }

    fn next(&mut self, rate: f32, random: &mut Random) -> [f32; 2] {
        if self.wait == 0 {
            if self.sparks == 0 {
                self.sparks = random.between(4.0, 10.0) as u32;
                if random.between(0.0, 1.0) < 0.25 {
                    self.pop.start(
                        rate,
                        random.between(125.0, 255.0),
                        0.024,
                        random.between(0.12, 0.19),
                        random.between(-0.4, 0.4),
                    );
                }
            }
            self.sparks -= 1;
            let time = random.between(0.013, 0.022);
            self.ember.start(rate, time, random.between(0.115, 0.188), random);
            self.wait = if self.sparks == 0 {
                random.seconds(rate, 0.24, 0.62)
            } else {
                random.seconds(rate, 0.020, 0.056)
            };
        }
        self.wait -= 1;
        let mut out = self.coals.next(random);
        let [l, r] = self.flame.next(random);
        out[0] += l;
        out[1] += r;
        self.ember.add(&mut out, random);
        self.pop.add(&mut out);
        out
    }
}

pub(super) struct Vinyl {
    groove: Band,
    grain: Crackle,
    tick: Strike,
    next_tick: u32,
    wait: u32,
    hum: [f32; 2],
    rotation: [f32; 2],
    turn: u32,
    period: u32,
    wear: f32,
}

impl Sound for Vinyl {
    fn new(rate: f32) -> Self {
        let (sin, cos) = (TAU * 50.0 / rate).sin_cos();
        Self {
            groove: Band::new(rate, 330.0, 3_800.0, 0.022),
            grain: Crackle::default(),
            tick: Strike::default(),
            next_tick: 0,
            wait: 0,
            hum: [1.0, 0.0],
            rotation: [cos, sin],
            turn: 0,
            period: (1.8 * rate).round() as u32,
            wear: 0.0,
        }
    }

    fn next(&mut self, rate: f32, random: &mut Random) -> [f32; 2] {
        // 33 1/3 rpm. More dust near the same azimuth on adjacent grooves, with an
        // occasional longer scratch. Never replay the same sequence of clicks.
        if self.turn == 0 {
            self.wear = random.between(0.0, 1.0);
            let [x, y] = self.hum;
            let norm = (x * x + y * y).sqrt().recip();
            self.hum = [x * norm, y * norm];
        }
        if self.wait == 0 {
            let scratch = self.turn < self.period / 18 && self.wear > 0.6;
            if self.next_tick == 0 {
                // A larger speck kicks the stylus. Let it ring briefly above the fine dust.
                self.tick.start(
                    rate,
                    random.between(1_100.0, 1_760.0),
                    0.0011,
                    random.between(0.155, 0.235),
                    random.between(-0.18, 0.18),
                );
                self.next_tick = random.seconds(rate, 0.12, 0.40);
                self.grain = Crackle::default();
            } else {
                self.grain.start(rate, 0.0016, random.between(0.036, 0.110), random);
            }
            self.wait = random.seconds(rate, 0.001, if scratch { 0.008 } else { 0.017 });
        }
        self.wait -= 1;
        self.next_tick = self.next_tick.saturating_sub(1);
        self.turn += 1;
        if self.turn == self.period {
            self.turn = 0;
        }

        let [x, y] = self.hum;
        let [c, s] = self.rotation;
        self.hum = [c * x - s * y, s * x + c * y];
        let hum = y * (0.004 + 0.003 * x);
        let [l, r] = self.groove.next(random);
        let mut out = [l + hum, r + hum];
        self.grain.add(&mut out, random);
        self.tick.add(&mut out);
        out
    }
}

pub(super) struct Train {
    wheels: Band,
    rails: Band,
    thump: Strike,
    clack: Strike,
    second: bool,
    wait: u32,
    interval: f32,
}

impl Sound for Train {
    fn new(rate: f32) -> Self {
        Self {
            wheels: Band::new(rate, 31.0, 148.0, 0.023),
            rails: Band::new(rate, 290.0, 1_050.0, 0.009),
            thump: Strike::default(),
            clack: Strike::default(),
            second: false,
            wait: 0,
            interval: 0.72,
        }
    }

    fn next(&mut self, rate: f32, random: &mut Random) -> [f32; 2] {
        if self.wait == 0 {
            let force = random.between(0.82, 1.12) * if self.second { 0.8 } else { 1.0 };
            let position = if self.second { 0.19 } else { -0.19 };
            self.thump
                .start(rate, random.between(83.0, 98.0), 0.060, 0.108 * force, position);
            self.clack
                .start(rate, random.between(530.0, 690.0), 0.017, 0.066 * force, position);
            if !self.second {
                self.interval = 0.9 * self.interval + 0.1 * random.between(0.59, 0.85);
            }
            let spacing = if self.second { 0.82 } else { 0.18 };
            self.wait = (rate * self.interval * spacing).round() as u32;
            self.second = !self.second;
        }
        self.wait -= 1;
        let mut out = self.wheels.next(random);
        let [l, r] = self.rails.next(random);
        out[0] += l;
        out[1] += r;
        self.thump.add(&mut out);
        self.clack.add(&mut out);
        out
    }
}

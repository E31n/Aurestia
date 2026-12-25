use super::Sound;
use super::synthesis::{Band, Random, Ring, Strike};

pub(super) struct Rain {
    spray: Band,
    drops: [Strike; 8],
    slot: usize,
    until_drop: u32,
}

impl Sound for Rain {
    fn new(rate: f32) -> Self {
        Self {
            spray: Band::new(rate, 260.0, 3_600.0, 0.026),
            drops: [Strike::default(); 8],
            slot: 0,
            until_drop: 0,
        }
    }

    fn next(&mut self, rate: f32, random: &mut Random) -> [f32; 2] {
        if self.until_drop == 0 {
            let size = random.between(0.0, 1.0);
            let hz = random.between(1_450.0, 3_400.0) * (1.0 - 0.58 * size);
            self.drops[self.slot].start(
                rate,
                hz,
                0.004 + 0.006 * size,
                0.013 + 0.043 * size,
                random.between(-0.68, 0.68),
            );
            self.slot = (self.slot + 1) % self.drops.len();
            self.until_drop = random.seconds(rate, 0.001, 0.016);
        }
        self.until_drop -= 1;
        let mut out = self.spray.next(random);
        for drop in &mut self.drops {
            drop.add(&mut out);
        }
        out
    }
}

pub(super) struct Wind {
    air: Band,
    low: Ring,
    high: Ring,
    drive: f32,
    gust: f32,
    step: f32,
    remaining: u32,
    control: u32,
}

impl Sound for Wind {
    fn new(rate: f32) -> Self {
        Self {
            air: Band::new(rate, 48.0, 430.0, 0.024),
            low: Ring::default(),
            high: Ring::default(),
            drive: 0.015 * (4.0 / (rate * 0.012)).sqrt(),
            gust: 1.0,
            step: 0.0,
            remaining: 0,
            control: 0,
        }
    }

    fn next(&mut self, rate: f32, random: &mut Random) -> [f32; 2] {
        if self.remaining == 0 {
            self.remaining = random.seconds(rate, 0.36, 1.55);
            self.step = (random.between(0.58, 1.46) - self.gust) / self.remaining as f32;
        }
        self.remaining -= 1;
        self.gust += self.step;
        if self.control == 0 {
            self.control = 64;
            self.low.tune(rate, 95.0 + 185.0 * self.gust, 0.012);
            self.high.tune(rate, 380.0 + 310.0 * self.gust * self.gust, 0.006);
        }
        self.control -= 1;
        let [x, y] = random.noise();
        self.low.strike(self.drive * x);
        self.high.strike(self.drive * y);
        let low = self.low.next();
        let high = self.high.next();
        let [l, r] = self.air.next(random);
        [
            self.gust * (l + 1.15 * low + 0.8 * high),
            self.gust * (r + 0.85 * low + 1.2 * high),
        ]
    }
}

struct Swell {
    age: u32,
    length: u32,
}

impl Swell {
    fn next(&mut self, rate: f32, random: &mut Random) -> (f32, f32) {
        if self.age >= self.length {
            self.age = 0;
            self.length = random.seconds(rate, 7.0, 12.0);
        }
        let phase = self.age as f32 / self.length as f32;
        self.age += 1;
        // The wash piles up quickly, breaks, then drains over the remaining two thirds.
        let water = (phase * 3.0).min((1.0 - phase) * 1.5);
        let foam = ((phase - 0.26) * 12.0).clamp(0.0, 1.0) * ((1.0 - phase) * 1.5).min(1.0);
        (water, foam * foam)
    }
}

pub(super) struct Waves {
    surf: Band,
    hiss: Band,
    near: Swell,
    far: Swell,
}

impl Sound for Waves {
    fn new(rate: f32) -> Self {
        Self {
            surf: Band::new(rate, 42.0, 440.0, 1.0),
            hiss: Band::new(rate, 760.0, 4_500.0, 1.0),
            near: Swell { age: 0, length: 0 },
            far: Swell {
                age: (4.0 * rate) as u32,
                length: (9.0 * rate) as u32,
            },
        }
    }

    fn next(&mut self, rate: f32, random: &mut Random) -> [f32; 2] {
        let (a, foam_a) = self.near.next(rate, random);
        let (b, foam_b) = self.far.next(rate, random);
        let [lo_l, lo_r] = self.surf.next(random);
        let [hi_l, hi_r] = self.hiss.next(random);
        [
            lo_l * (0.012 + 0.020 * a + 0.012 * b) + hi_l * (0.003 + 0.024 * foam_a + 0.012 * foam_b),
            lo_r * (0.012 + 0.012 * a + 0.020 * b) + hi_r * (0.003 + 0.012 * foam_a + 0.024 * foam_b),
        ]
    }
}

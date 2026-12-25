use super::synthesis::{Band, Random, Ring, Strike, pan};
use super::Sound;

#[derive(Clone, Copy, Default)]
struct Voice {
    vowel: [Ring; 2],
    pitch: f32,
    pitch_step: f32,
    phase: f32,
    first: f32,
    second: f32,
    glide: f32,
    pan: f32,
    age: u32,
    duration: u32,
    restart: u32,
}

impl Voice {
    fn syllable(&mut self, rate: f32, random: &mut Random) {
        self.age = 0;
        self.duration = random.seconds(rate, 0.12, 0.34);
        self.restart = self.duration + random.seconds(rate, 0.025, 0.16);
        self.pitch = random.between(96.0, 225.0) / rate;
        self.pitch_step = self.pitch * random.between(-0.17, 0.14) / self.duration as f32;
        self.first = random.between(320.0, 780.0);
        self.second = random.between(950.0, 2_280.0);
        self.glide = random.between(-120.0, 120.0) * 64.0 / self.duration as f32;
        self.pan = random.between(-0.53, 0.53);
    }

    fn add(&mut self, rate: f32, random: &mut Random, out: &mut [f32; 2]) {
        if self.age == self.restart {
            self.syllable(rate, random);
        }
        let age = self.age;
        self.age += 1;
        if age >= self.duration {
            return;
        }
        if age.is_multiple_of(64) {
            self.vowel[0].tune(rate, self.first, 0.0035);
            self.vowel[1].tune(rate, self.second, 0.0025);
            self.first += self.glide;
            self.second -= self.glide * 1.6;
        }

        // A quasi-periodic glottal pulse excites two formants. The voices share no
        // words, clock or pitch contour. Their consonants merge into the room noise.
        self.pitch += self.pitch_step;
        self.phase += self.pitch;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            self.vowel[0].strike(0.036);
            self.vowel[1].strike(0.022);
        }
        let t = age as f32 / self.duration as f32;
        let envelope = (t * 3.0).min((1.0 - t) * 1.5);
        let x = self.vowel[0].next() + self.vowel[1].next();
        pan(out, x * envelope, self.pan);
    }
}

pub(super) struct Cafe {
    room: Band,
    voices: [Voice; 8],
    cup: [Strike; 3],
    wait: u32,
}

impl Sound for Cafe {
    fn new(rate: f32) -> Self {
        Self {
            room: Band::new(rate, 120.0, 1_050.0, 0.022),
            voices: [Voice::default(); 8],
            cup: [Strike::default(); 3],
            wait: (rate * 1.3) as u32,
        }
    }

    fn next(&mut self, rate: f32, random: &mut Random) -> [f32; 2] {
        if self.wait == 0 {
            let hz = random.between(870.0, 1_530.0);
            let position = random.between(-0.5, 0.5);
            self.cup[0].start(rate, hz, 0.105, 0.058, position);
            self.cup[1].start(rate, hz * 1.61, 0.058, 0.033, position);
            self.cup[2].start(rate, hz * 2.32, 0.037, 0.026, position);
            self.wait = random.seconds(rate, 1.8, 6.5);
        }
        self.wait -= 1;
        let mut out = self.room.next(random);
        for voice in &mut self.voices {
            voice.add(rate, random, &mut out);
        }
        for mode in &mut self.cup {
            mode.add(&mut out);
        }
        out
    }
}

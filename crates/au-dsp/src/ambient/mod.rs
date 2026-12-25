//! Independent, deterministic sound models mixed after the song's EQ and crossfade.

mod cafe;
mod synthesis;
mod texture;
mod weather;

use std::f64::consts::FRAC_PI_2;
use std::fmt;

use au_contracts::audio::{AmbientLayer, DspSettings};

use self::cafe::Cafe;
use self::synthesis::Random;
use self::texture::{Brown, Fire, Train, Vinyl};
use self::weather::{Rain, Waves, Wind};
use crate::chain::{Block, Node};

pub const SOUNDS: [&str; 8] = ["rain", "brown-noise", "vinyl", "cafe", "fire", "wind", "train", "waves"];

pub fn fade_frames(rate: u32) -> u32 {
    (rate * 3).div_ceil(10)
}

trait Sound {
    fn new(rate: f32) -> Self;
    fn next(&mut self, rate: f32, random: &mut Random) -> [f32; 2];
}

// Retiring a sound in the audio callback must never free a heap allocation.
#[allow(
    clippy::large_enum_variant,
    reason = "all generator state stays inline through retirement"
)]
enum Generator {
    Rain(Rain),
    Brown(Brown),
    Vinyl(Vinyl),
    Cafe(Cafe),
    Fire(Fire),
    Wind(Wind),
    Train(Train),
    Waves(Waves),
}

impl Generator {
    fn new(name: &str, rate: f32) -> Option<Self> {
        Some(match name {
            "rain" => Self::Rain(Rain::new(rate)),
            "brown-noise" => Self::Brown(Brown::new(rate)),
            "vinyl" => Self::Vinyl(Vinyl::new(rate)),
            "cafe" => Self::Cafe(Cafe::new(rate)),
            "fire" => Self::Fire(Fire::new(rate)),
            "wind" => Self::Wind(Wind::new(rate)),
            "train" => Self::Train(Train::new(rate)),
            "waves" => Self::Waves(Waves::new(rate)),
            _ => return None,
        })
    }

    fn next(&mut self, rate: f32, random: &mut Random) -> [f32; 2] {
        match self {
            Self::Rain(s) => s.next(rate, random),
            Self::Brown(s) => s.next(rate, random),
            Self::Vinyl(s) => s.next(rate, random),
            Self::Cafe(s) => s.next(rate, random),
            Self::Fire(s) => s.next(rate, random),
            Self::Wind(s) => s.next(rate, random),
            Self::Train(s) => s.next(rate, random),
            Self::Waves(s) => s.next(rate, random),
        }
    }
}

#[derive(Default)]
struct Fade {
    gain: f32,
    target: f32,
    from: f32,
    left: u32,
    phase: [f64; 2],
    rotation: [f64; 2],
}

impl Fade {
    fn to(&mut self, target: f32, frames: u32) {
        if target == self.target {
            return;
        }
        self.from = self.gain;
        self.target = target;
        self.left = frames;
        self.phase = [1.0, 0.0];
        let (s, c) = (FRAC_PI_2 / f64::from(frames)).sin_cos();
        self.rotation = [c, s];
    }

    fn next(&mut self) -> f32 {
        if self.left != 0 {
            self.left -= 1;
            if self.left == 0 {
                self.gain = self.target;
            } else {
                let [x, y] = self.phase;
                let [c, s] = self.rotation;
                self.phase = [c * x - s * y, s * x + c * y];
                // Interpolate power so simultaneous additions and removals are complementary.
                let a = self.from * self.phase[0] as f32;
                let b = self.target * self.phase[1] as f32;
                self.gain = (a * a + b * b).sqrt();
            }
        }
        self.gain
    }
}

struct Layer {
    name: &'static str,
    random: Random,
    source: Generator,
    fade: Fade,
    removing: bool,
    dc: [f32; 2],
}

impl Layer {
    fn next(&mut self, rate: f32, pole: f32) -> [f32; 2] {
        let [l, r] = self.source.next(rate, &mut self.random);
        // Regular trains of one-sided impulses in voices and wheel impacts can bias the mean.
        self.dc[0] += pole * (l - self.dc[0]);
        self.dc[1] += pole * (r - self.dc[1]);
        let gain = self.fade.next();
        [(l - self.dc[0]) * gain, (r - self.dc[1]) * gain]
    }

    fn mix(&mut self, samples: &mut [f32], channels: usize, rate: u32) -> bool {
        let retiring = self.removing;
        let count = if retiring {
            samples.len().min(self.fade.left as usize * channels)
        } else {
            samples.len()
        };
        let rate = rate as f32;
        let pole = std::f32::consts::TAU * 4.0 / rate;
        let samples = &mut samples[..count];
        if channels == 2 {
            for frame in samples.as_chunks_mut::<2>().0 {
                let [l, r] = self.next(rate, pole);
                frame[0] += l;
                frame[1] += r;
            }
        } else {
            for frame in samples.chunks_exact_mut(channels) {
                let pair = self.next(rate, pole);
                if channels == 1 {
                    frame[0] += (pair[0] + pair[1]) * 0.5;
                } else {
                    for (i, sample) in frame.iter_mut().enumerate() {
                        *sample += pair[i % 2];
                    }
                }
            }
        }
        !retiring || self.fade.left != 0
    }
}

pub struct AmbientMixer {
    rate: u32,
    layers: Vec<Layer>,
}

impl fmt::Debug for AmbientMixer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AmbientMixer")
            .field("rate", &self.rate)
            .field("layers", &self.layers.len())
            .finish()
    }
}

impl Default for AmbientMixer {
    fn default() -> Self {
        Self {
            rate: 48_000,
            layers: Vec::new(),
        }
    }
}

impl AmbientMixer {
    pub fn new() -> Self {
        Self::default()
    }

    /// One slot per known sound. The last setting for a repeated name wins.
    pub fn set_layers(&mut self, layers: &[AmbientLayer]) {
        let frames = fade_frames(self.rate);
        for (index, name) in SOUNDS.into_iter().enumerate() {
            let request = layers.iter().rfind(|l| l.sound == name);
            let volume = request.map_or(0.0, |l| {
                if l.volume.is_finite() {
                    l.volume.clamp(0.0, 1.0)
                } else {
                    0.0
                }
            });
            let target = volume * volume * volume;
            if let Some(layer) = self.layers.iter_mut().find(|l| l.name == name) {
                layer.removing = request.is_none();
                layer.fade.to(target, frames);
            } else if request.is_some()
                && let Some(source) = Generator::new(name, self.rate as f32)
            {
                let mut fade = Fade::default();
                fade.to(target, frames);
                self.layers.push(Layer {
                    name,
                    random: Random(0x9e37_79b9_7f4a_7c15_u64.wrapping_mul(index as u64 + 1)),
                    source,
                    fade,
                    removing: false,
                    dc: [0.0; 2],
                });
            }
        }
    }
}

impl Node for AmbientMixer {
    fn configure(&mut self, _dsp: &DspSettings, sample_rate: u32, _channels: usize) {
        let rate = sample_rate.clamp(8_000, 192_000);
        if self.rate != rate {
            self.rate = rate;
            for layer in &mut self.layers {
                if let Some(source) = Generator::new(layer.name, rate as f32) {
                    layer.source = source;
                    layer.dc = [0.0; 2];
                    let target = layer.fade.target;
                    layer.fade = Fade::default();
                    layer.fade.to(target, fade_frames(rate));
                }
            }
        }
    }

    fn process(&mut self, block: Block<'_>) {
        if (1..=8).contains(&block.channels) {
            self.layers
                .retain_mut(|layer| layer.mix(block.samples, block.channels, self.rate));
        }
    }

    fn reset(&mut self) {
        // A song seek or pause does not rewind the soundscape.
    }
}

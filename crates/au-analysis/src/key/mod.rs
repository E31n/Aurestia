//! Tuning-aware key estimation and distance on the Camelot wheel.

use std::f32::consts::TAU;

use au_contracts::model::MusicalKey;
use realfft::num_complex::Complex32;

use crate::beat::spectrum::Spectrum;

/// Shortest path in fifths, plus one step to change between relative modes.
pub fn harmonic_distance(a: MusicalKey, b: MusicalKey) -> u8 {
    let fifths = |key: MusicalKey| ((key.pitch_class % 12 + 3 * u8::from(key.minor)) * 7) % 12;
    let delta = fifths(a).abs_diff(fifths(b));
    delta.min(12 - delta) + u8::from(a.minor != b.minor)
}

/// Analyse mono PCM at 8–192 kHz. The second value is the correlation margin
/// over the best non-neighbour. Silence returns C major with zero confidence.
pub fn key(pcm: &[f32], rate: u32) -> (MusicalKey, f32) {
    let mut analysis = KeyAnalyzer::new(rate);
    analysis.push(pcm);
    analysis.finish()
}

const WINDOW: usize = 4096;

/// Incremental analysis with fixed storage. Drop between blocks to cancel.
pub struct KeyAnalyzer {
    spectrum: Spectrum,
    pitches: Pitches,
}

impl KeyAnalyzer {
    pub fn new(rate: u32) -> Self {
        let rate = rate.clamp(8000, 192000);
        let bin_hz = rate as f32 / (Spectrum::stride(rate) * WINDOW) as f32;
        Self {
            spectrum: Spectrum::new(WINDOW, rate, WINDOW / 2, false),
            pitches: Pitches {
                bin_hz,
                cents: [0.0; 1200],
                peaks: Vec::with_capacity(WINDOW / 4),
            },
        }
    }

    pub fn push(&mut self, pcm: &[f32]) {
        self.spectrum.push(pcm, |bins| self.pitches.observe(bins));
    }

    pub fn finish(mut self) -> (MusicalKey, f32) {
        self.spectrum.finish(|bins| self.pitches.observe(bins));
        classify(self.pitches.chroma())
    }
}

struct Pitches {
    bin_hz: f32,
    // Keep cent resolution until we know the tuning of the entire track.
    cents: [f32; 1200],
    peaks: Vec<(usize, f32)>,
}

impl Pitches {
    fn observe(&mut self, bins: &[Complex32]) {
        let start = (55.0 / self.bin_hz).floor() as usize;
        let end = (2000.0 / self.bin_hz).ceil() as usize;
        let mut power = 0.0;
        let mut peak = 0.0_f32;
        for bin in &bins[start..=end] {
            let p = bin.norm_sqr();
            power += p;
            peak = peak.max(p);
        }
        if peak < 1e-10 {
            return;
        }

        self.peaks.clear();
        let mut total = 0.0;
        for i in start..=end {
            let middle = bins[i].norm_sqr();
            if middle < peak * 0.001 {
                continue;
            }
            let left = bins[i - 1].norm_sqr();
            let right = bins[i + 1].norm_sqr();
            if middle <= left || middle < right {
                continue;
            }

            // Quadratic interpolation of log power resolves pitches between
            // bins, especially important near the bottom of the bass register.
            let a = (left.max(1e-20) / middle).ln();
            let b = (right.max(1e-20) / middle).ln();
            let offset = 0.5 * (a - b) / (a + b);
            let hz = (i as f32 + offset) * self.bin_hz;
            if !(55.0..=2000.0).contains(&hz) {
                continue;
            }
            let note = 9.0 + 12.0 * (hz / 440.0).log2();
            let cent = (100.0 * note).round() as i32;
            let weight = middle.sqrt() * fundamental_weight(bins, i, start, middle);
            self.peaks.push((cent.rem_euclid(1200) as usize, weight));
            total += weight;
        }

        // Normalise within a frame, then weight time by in-band RMS. A busy
        // frame should not win just because it has many partials.
        if total > 0.0 {
            let scale = power.sqrt() / total;
            for &(cent, weight) in &self.peaks {
                self.cents[cent] += weight * scale;
            }
        }
    }

    fn chroma(&self) -> [f32; 12] {
        // The circular mean wraps detunings at +/-50 cents without pulling
        // peaks on opposite sides of a semitone boundary towards A440.
        let mut x = 0.0;
        let mut y = 0.0;
        for (i, &mass) in self.cents.iter().enumerate() {
            let (sin, cos) = (TAU * (i % 100) as f32 / 100.0).sin_cos();
            x += cos * mass;
            y += sin * mass;
        }
        let tuning = y.atan2(x) / TAU;
        let mut chroma = [0.0; 12];
        for (i, &mass) in self.cents.iter().enumerate() {
            let pitch = i as f32 / 100.0 - tuning;
            let nearest = pitch.round();
            let distance = pitch - nearest;
            let weight = (1.0 - 4.0 * distance * distance).max(0.0);
            chroma[(nearest as i32).rem_euclid(12) as usize] += mass * weight;
        }
        chroma
    }
}

fn fundamental_weight(bins: &[Complex32], i: usize, start: usize, power: f32) -> f32 {
    // Check for a stronger fundamental rather than suppressing treble notes
    // indiscriminately. Octaves fold onto the same pitch class.
    let mut weight = 1.0_f32;
    for multiple in 2_usize..=6 {
        let lower = (i + multiple / 2) / multiple;
        if lower < start {
            break;
        }
        let relative = bins[lower].norm_sqr() / power;
        let penalty = if multiple.is_power_of_two() { 0.25 } else { 1.0 };
        weight = weight.min(1.0 / (1.0 + penalty * relative));
    }
    weight
}

// Krumhansl & Kessler (1982), "Tracing the dynamic changes in perceived
// tonal organization in a spatial representation of musical keys".
// Probe-tone ratings in chromatic order, starting at the tonic.
const MAJOR: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

fn normalize(values: &mut [f32; 12]) {
    let mean = values.iter().sum::<f32>() / 12.0;
    let mut power = 0.0;
    for v in values.iter_mut() {
        *v -= mean;
        power += *v * *v;
    }
    if power > 0.0 {
        let norm = power.sqrt();
        for v in values {
            *v /= norm;
        }
    }
}

fn classify(mut chroma: [f32; 12]) -> (MusicalKey, f32) {
    normalize(&mut chroma);
    let mut scores = [0.0; 24];
    let mut best = 0;
    for (mode, mut profile) in [MAJOR, MINOR].into_iter().enumerate() {
        normalize(&mut profile);
        for root in 0..12 {
            let index = mode * 12 + root;
            scores[index] = profile
                .iter()
                .enumerate()
                .map(|(i, v)| v * chroma[(root + i) % 12])
                .sum();
            if scores[index] > scores[best] {
                best = index;
            }
        }
    }
    let from_index = |i: usize| MusicalKey {
        pitch_class: (i % 12) as u8,
        minor: i >= 12,
    };
    let key = from_index(best);
    let other = scores
        .iter()
        .enumerate()
        .filter(|(i, _)| harmonic_distance(key, from_index(*i)) > 1)
        .map(|(_, &score)| score)
        .fold(-1.0, f32::max);
    (key, (scores[best] - other).clamp(0.0, 1.0))
}

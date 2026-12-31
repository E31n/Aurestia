//! Frequencies and beat, for visualisers.

mod analysis;

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

use analysis::{advance, fill_window, hann, plan_bands};

const MAIN_LEN: usize = 2_048;
const BASS_LEN: usize = 4_096;
const RING_LEN: usize = BASS_LEN;
const WAVE_LEN: usize = 128;
const WAVE_WINDOW: usize = 1_024;
const WAVE_STRIDE: usize = WAVE_WINDOW / WAVE_LEN;

const LOW_HZ: f32 = 50.0;
const HIGH_HZ: f32 = 10_000.0;
const BASS_BAR_HZ: f32 = 300.0;
const LOW_BAND_LOW_HZ: f32 = 20.0;
const LOW_BAND_HIGH_HZ: f32 = 250.0;
const SAMPLE_LIMIT: f32 = 16.0;

const ATTACK_TAU: f32 = 0.003;
const FALL_TIME: f32 = 0.5;
const REF_TAU: f32 = 0.25;
const BAR_GAMMA: f32 = 1.3;

const BEAT_TAU: f32 = 0.18;
const BEAT_BASELINE_TAU: f32 = 0.4;
const BEAT_ON_RATIO: f32 = 1.6;
const BEAT_REARM_RATIO: f32 = 1.15;
const BEAT_MIN_GAP: f32 = 0.12;
const BEAT_FLOOR: f32 = 0.002;

/// One frame of numbers for the visualisers. Every value stays within 0..=1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub bars: Vec<f32>,
    pub wave: Vec<f32>,
    pub level: f32,
    pub low: f32,
    pub beat: f32,
}

/// Turns whatever mono samples arrived since the last display frame into bars, a waveform, a level and a beat.
pub struct Analyzer {
    bands: Vec<analysis::BarBand>,
    display_weights: Option<Vec<f32>>,
    low_band: (usize, usize),
    ring: Vec<f32>,
    write: usize,
    filled: usize,
    hann_main: Vec<f32>,
    hann_bass: Vec<f32>,
    hann_bass_sq: f32,
    fft_main: Arc<dyn RealToComplex<f32>>,
    fft_bass: Arc<dyn RealToComplex<f32>>,
    input_main: Vec<f32>,
    output_main: Vec<Complex<f32>>,
    scratch_main: Vec<Complex<f32>>,
    input_bass: Vec<f32>,
    output_bass: Vec<Complex<f32>>,
    scratch_bass: Vec<Complex<f32>>,
    mag_main: Vec<f32>,
    mag_bass: Vec<f32>,
    raw_bars: Vec<f32>,
    frame: Frame,
    bar_ref: f32,
    level_ref: f32,
    wave_ref: f32,
    beat_baseline: f32,
    beat_cooldown: f32,
    beat_armed: bool,
}

impl Analyzer {
    pub fn new(sample_rate: u32, bars: usize) -> Self {
        let rate = sample_rate.max(1);
        let mut planner = RealFftPlanner::<f32>::new();
        let fft_main = planner.plan_fft_forward(MAIN_LEN);
        let fft_bass = planner.plan_fft_forward(BASS_LEN);
        let hann_main = hann(MAIN_LEN);
        let hann_bass = hann(BASS_LEN);
        let hann_bass_sq: f32 = hann_bass.iter().map(|&weight| weight * weight).sum();
        let (bands, low_band) = plan_bands(rate, bars);
        let input_main = fft_main.make_input_vec();
        let output_main = fft_main.make_output_vec();
        let scratch_main = fft_main.make_scratch_vec();
        let input_bass = fft_bass.make_input_vec();
        let output_bass = fft_bass.make_output_vec();
        let scratch_bass = fft_bass.make_scratch_vec();
        let mag_main = vec![0.0; output_main.len()];
        let mag_bass = vec![0.0; output_bass.len()];
        Self {
            bands,
            display_weights: None,
            low_band,
            ring: vec![0.0; RING_LEN],
            write: 0,
            filled: 0,
            hann_main,
            hann_bass,
            hann_bass_sq,
            fft_main,
            fft_bass,
            input_main,
            output_main,
            scratch_main,
            input_bass,
            output_bass,
            scratch_bass,
            mag_main,
            mag_bass,
            raw_bars: vec![0.0; bars],
            frame: Frame {
                bars: vec![0.0; bars],
                wave: vec![0.5; WAVE_LEN],
                level: 0.0,
                low: 0.0,
                beat: 0.0,
            },
            bar_ref: 0.0,
            level_ref: 0.0,
            wave_ref: 0.0,
            beat_baseline: 0.0,
            beat_cooldown: 0.0,
            beat_armed: true,
        }
    }

    /// One full-resolution transform for the player. The UI already applies its
    /// own release curve, so deliver instantaneous levels with some headroom.
    /// Other DSP clients keep the original logarithmic analysis and envelope.
    pub fn for_display(sample_rate: u32, bars: usize) -> Self {
        let mut analyzer = Self::new(sample_rate, bars);
        let bin_hz = sample_rate.max(1) as f32 / BASS_LEN as f32;
        let first = ((LOW_HZ / bin_hz).round() as usize).clamp(1, BASS_LEN / 2);
        let end = ((HIGH_HZ / bin_hz).ceil() as usize).clamp(first + 1, BASS_LEN / 2 + 1);
        let count = bars.min(end - first);
        // Reserve one FFT bin per bar before distributing the remaining bins
        // logarithmically. Low notes used to repeat across several neighbours.
        let extra = (end - first - count) as f32;
        let mut start = first;
        let mut weights = Vec::with_capacity(count);
        analyzer.bands.truncate(count);
        analyzer.frame.bars.truncate(count);
        analyzer.raw_bars.truncate(count);
        for (i, band) in analyzer.bands.iter_mut().enumerate() {
            let t = (i + 1) as f32 / count as f32;
            let stop = first + i + 1 + (extra * (4.5 * t).exp_m1() / 4.5_f32.exp_m1()).round() as usize;
            *band = analysis::BarBand {
                bass: true,
                start,
                end: stop,
            };
            // A gentle tilt keeps the kick from setting the gain for the
            // entire spectrum. Stop boosting above the presence range.
            let hz = (start + stop - 1) as f32 * 0.5 * bin_hz;
            weights.push((hz.min(4000.0) / 1000.0).sqrt());
            start = stop;
        }
        analyzer.display_weights = Some(weights);
        analyzer
    }

    /// Feeds the samples that arrived since the previous call and returns the updated frame.
    pub fn frame(&mut self, samples: &[f32], dt: f32) -> &Frame {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        self.append(samples);

        if self.display_weights.is_none() {
            let _ = fill_window(
                &self.ring,
                self.write,
                self.filled,
                &self.hann_main,
                &mut self.input_main,
            );
            if self
                .fft_main
                .process_with_scratch(&mut self.input_main, &mut self.output_main, &mut self.scratch_main)
                .is_err()
            {
                self.output_main.fill(Complex::new(0.0, 0.0));
            }
        }
        let bass_stats = fill_window(
            &self.ring,
            self.write,
            self.filled,
            &self.hann_bass,
            &mut self.input_bass,
        );
        if self
            .fft_bass
            .process_with_scratch(&mut self.input_bass, &mut self.output_bass, &mut self.scratch_bass)
            .is_err()
        {
            self.output_bass.fill(Complex::new(0.0, 0.0));
        }

        if self.display_weights.is_none() {
            let main_scale = 4.0 / MAIN_LEN as f32;
            for (magnitude, value) in self.mag_main.iter_mut().zip(&self.output_main) {
                *magnitude = value.norm() * main_scale;
            }
        }
        let bass_scale = 4.0 / BASS_LEN as f32;
        for (magnitude, value) in self.mag_bass.iter_mut().zip(&self.output_bass) {
            *magnitude = value.norm() * bass_scale;
        }

        let mut max_mag = 0.0_f32;
        for (i, (raw, band)) in self.raw_bars.iter_mut().zip(&self.bands).enumerate() {
            let spectrum = if band.bass { &self.mag_bass } else { &self.mag_main };
            let peak = spectrum
                .get(band.start..band.end)
                .map_or(0.0, |bins| bins.iter().fold(0.0_f32, |peak, &value| peak.max(value)));
            let peak = self.display_weights.as_ref().map_or(peak, |weights| peak * weights[i]);
            *raw = peak;
            if peak > max_mag {
                max_mag = peak;
            }
        }

        let ref_decay = (-dt / REF_TAU).exp();
        self.bar_ref *= ref_decay;
        if max_mag > self.bar_ref {
            self.bar_ref = max_mag;
        }
        let attack = if dt > 0.0 { 1.0 - (-dt / ATTACK_TAU).exp() } else { 0.0 };
        let fall_step = dt / FALL_TIME;
        for (value, &raw) in self.frame.bars.iter_mut().zip(&self.raw_bars) {
            if self.display_weights.is_some() {
                *value = 0.85 * (raw / self.bar_ref.max(1e-6)).clamp(0.0, 1.0).powf(0.8);
                continue;
            }
            let target = if self.bar_ref > 0.0 {
                (raw / self.bar_ref).clamp(0.0, 1.0).powf(BAR_GAMMA)
            } else {
                0.0
            };
            advance(value, target, attack, fall_step);
        }

        let rms = if self.hann_bass_sq > 0.0 {
            (bass_stats.weighted_sq / self.hann_bass_sq).sqrt()
        } else {
            0.0
        };
        self.level_ref *= ref_decay;
        if rms > self.level_ref {
            self.level_ref = rms;
        }
        let level_target = if self.level_ref > 0.0 {
            (rms / self.level_ref).clamp(0.0, 1.0)
        } else {
            0.0
        };
        advance(&mut self.frame.level, level_target, attack, fall_step);

        let low_sum = self
            .mag_bass
            .get(self.low_band.0..self.low_band.1)
            .map_or(0.0, |bins| bins.iter().map(|&value| value * value).sum::<f32>());
        let total_sum: f32 = self.mag_bass.iter().skip(1).map(|&value| value * value).sum();
        let low_target = if total_sum > 0.0 {
            (low_sum / total_sum).clamp(0.0, 1.0).sqrt()
        } else {
            0.0
        };
        advance(&mut self.frame.low, low_target, attack, fall_step);

        self.wave_ref *= ref_decay;
        if bass_stats.peak > self.wave_ref {
            self.wave_ref = bass_stats.peak;
        }
        for (index, value) in self.frame.wave.iter_mut().enumerate() {
            let position = index * WAVE_STRIDE;
            let age = WAVE_WINDOW - 1 - position;
            let raw = if age < self.filled {
                let mut ring_index = self.write + RING_LEN - 1 - age;
                if ring_index >= RING_LEN {
                    ring_index -= RING_LEN;
                }
                self.ring[ring_index]
            } else {
                0.0
            };
            let normalized = if self.wave_ref > 0.0 {
                (raw / self.wave_ref).clamp(-1.0, 1.0)
            } else {
                0.0
            };
            *value = (0.5 + 0.5 * normalized).clamp(0.0, 1.0);
        }

        self.frame.beat *= (-dt / BEAT_TAU).exp();
        if self.frame.beat < BEAT_FLOOR {
            self.frame.beat = 0.0;
        }
        let beat_energy = bass_stats.raw_sq / BASS_LEN as f32;
        self.beat_cooldown = (self.beat_cooldown - dt).max(0.0);
        let ratio = if self.beat_baseline > 0.0 {
            beat_energy / self.beat_baseline
        } else if beat_energy > 0.0 {
            f32::INFINITY
        } else {
            0.0
        };
        if !self.beat_armed && self.beat_cooldown <= 0.0 && ratio < BEAT_REARM_RATIO {
            self.beat_armed = true;
        }
        if self.beat_armed && beat_energy > 0.0 && ratio > BEAT_ON_RATIO {
            self.frame.beat = 1.0;
            self.beat_armed = false;
            self.beat_cooldown = BEAT_MIN_GAP;
        }
        if dt > 0.0 {
            let alpha = 1.0 - (-dt / BEAT_BASELINE_TAU).exp();
            self.beat_baseline += (beat_energy - self.beat_baseline) * alpha;
        }
        self.frame.beat = self.frame.beat.clamp(0.0, 1.0);
        &self.frame
    }

    fn append(&mut self, samples: &[f32]) {
        if samples.len() >= RING_LEN {
            let tail = &samples[samples.len() - RING_LEN..];
            for (slot, &sample) in self.ring.iter_mut().zip(tail) {
                *slot = sanitize(sample);
            }
            self.write = 0;
            self.filled = RING_LEN;
            return;
        }
        for &sample in samples {
            self.ring[self.write] = sanitize(sample);
            self.write += 1;
            if self.write == RING_LEN {
                self.write = 0;
            }
        }
        self.filled = (self.filled + samples.len()).min(RING_LEN);
    }
}

fn sanitize(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-SAMPLE_LIMIT, SAMPLE_LIMIT)
    } else {
        0.0
    }
}

//! The tap contains a rolling snapshot. Read a complete bass window so repeated samples never
//! get spliced onto the end of the previous frame, even if the display missed a refresh.

use au_contracts::engine::{EngineApi, PlayStatus};
use au_dsp::spectrum::{Analyzer, Frame};
use gpui_kit::{App, EntityId, Global, Subscription, Task, Window};

use super::wave;
use crate::UiCx;

pub(super) const BINS: usize = 128;
const SAMPLES: usize = 4096;
const BASS_BINS: usize = 16;
const PULSES: usize = 3;
// sympHH spaces the six outlines three samples apart at 60 Hz. Sample by time,
// independent of the refresh rate, and share the trail across all canvases.
pub(super) const HALO_LAYERS: usize = 6;
const HALO_LAG: usize = 3;
const HALO_SAMPLES: usize = (HALO_LAYERS - 1) * HALO_LAG + 1;
const HALO_RATE: f32 = 60.0;
const WAVE_DELAY: usize = 6;
const WAVE_STEP: f32 = 0.035;
const CURVE_ATTACK_IN_TAU: f32 = 0.028;
const CURVE_ATTACK_OUT_TAU: f32 = 0.032;
const CURVE_RELEASE_IN_TAU: f32 = 0.09;
const CURVE_RELEASE_OUT_TAU: f32 = 0.11;
const CURVE_ATTACK_IN_REDUCED_TAU: f32 = 0.45;
const CURVE_ATTACK_OUT_REDUCED_TAU: f32 = 0.55;
const CURVE_RELEASE_IN_REDUCED_TAU: f32 = 0.65;
const CURVE_RELEASE_OUT_REDUCED_TAU: f32 = 0.75;
const CURVE_STOP_IN_TAU: f32 = 0.08;
const CURVE_STOP_OUT_TAU: f32 = 0.10;
const CURVE_STOP_IN_REDUCED_TAU: f32 = 0.20;
const CURVE_STOP_OUT_REDUCED_TAU: f32 = 0.22;
const WAVE_ATTACK_IN_TAU: f32 = 0.020;
const WAVE_ATTACK_OUT_TAU: f32 = 0.020;
const WAVE_RELEASE_IN_TAU: f32 = 0.065;
const WAVE_RELEASE_OUT_TAU: f32 = 0.075;
const WAVE_MID_ATTACK_TAU: f32 = 0.060;
const WAVE_MID_RELEASE_TAU: f32 = 0.12;
const WAVE_ECHO_ATTACK_TAU: f32 = 0.085;
const WAVE_ECHO_RELEASE_TAU: f32 = 0.16;
const WAVE_ATTACK_IN_REDUCED_TAU: f32 = 0.45;
const WAVE_ATTACK_OUT_REDUCED_TAU: f32 = 0.55;
const WAVE_RELEASE_IN_REDUCED_TAU: f32 = 0.65;
const WAVE_RELEASE_OUT_REDUCED_TAU: f32 = 0.75;
const WAVE_MID_ATTACK_REDUCED_TAU: f32 = 0.70;
const WAVE_MID_RELEASE_REDUCED_TAU: f32 = 0.90;
const WAVE_ECHO_ATTACK_REDUCED_TAU: f32 = 0.70;
const WAVE_ECHO_RELEASE_REDUCED_TAU: f32 = 0.90;
const WAVE_STOP_IN_TAU: f32 = 0.07;
const WAVE_STOP_OUT_TAU: f32 = 0.09;
const WAVE_STOP_MID_TAU: f32 = 0.11;
const WAVE_STOP_ECHO_TAU: f32 = 0.12;
const WAVE_STOP_IN_REDUCED_TAU: f32 = 0.18;
const WAVE_STOP_OUT_REDUCED_TAU: f32 = 0.20;
const WAVE_STOP_MID_REDUCED_TAU: f32 = 0.22;
const WAVE_STOP_ECHO_REDUCED_TAU: f32 = 0.24;
const SPIN_RADIANS_PER_SECOND: f32 = 0.22;
const BAR_V0: f32 = 0.35;
const BAR_GRAVITY: f32 = 4.2;
const PEAK_V0: f32 = 0.12;
const PEAK_GRAVITY: f32 = 2.6;
const BEAT_FALL: f32 = 0.35;
const BEAT_FALL_REDUCED: f32 = 0.45;
const PULSE_LIFE: f32 = 0.65;
const REST_EPS: f32 = 0.002;
pub(super) const COLUMNS: usize = 48;
pub(super) const ROWS: usize = 20;

/// The envelope, falling peak markers and short frequency history shared by every style.
/// Wave samples here are signed about zero, unlike the analyzer's 0.5 centre line.
pub struct DisplayFrame {
    bars: [f32; BINS],
    bar_vel: [f32; BINS],
    curve_in: [f32; BINS],
    curve: [f32; BINS],
    peaks: [f32; BINS],
    peak_vel: [f32; BINS],
    wave_target: [f32; BINS],
    wave: [f32; BINS],
    wave_mid: [f32; BINS],
    wave_delay: [[f32; BINS]; WAVE_DELAY],
    wave_head: usize,
    wave_elapsed: f32,
    wave_echo: [f32; BINS],
    history: [[f32; ROWS]; COLUMNS],
    head: usize,
    history_elapsed: f32,
    history_period: f32,
    history_number: usize,
    halo: [[f32; BINS]; HALO_SAMPLES],
    halo_head: usize,
    halo_fraction: f32,
    pub(super) rotation: f32,
    pub(super) history_gain: f32,
    beat: f32,
    prev_beat: f32,
    bass: f32,
    energy: f32,
    pulses: [f32; PULSES],
}

impl Default for DisplayFrame {
    fn default() -> Self {
        Self {
            bars: [0.0; BINS],
            bar_vel: [0.0; BINS],
            curve_in: [0.0; BINS],
            curve: [0.0; BINS],
            peaks: [0.0; BINS],
            peak_vel: [0.0; BINS],
            wave_target: [0.0; BINS],
            wave: [0.0; BINS],
            wave_mid: [0.0; BINS],
            wave_delay: [[0.0; BINS]; WAVE_DELAY],
            wave_head: 0,
            wave_elapsed: 0.0,
            wave_echo: [0.0; BINS],
            history: [[0.0; ROWS]; COLUMNS],
            head: 0,
            history_elapsed: 0.0,
            history_period: 0.05,
            history_number: 0,
            halo: [[0.0; BINS]; HALO_SAMPLES],
            halo_head: 0,
            halo_fraction: 0.0,
            rotation: 0.0,
            history_gain: 0.0,
            beat: 0.0,
            prev_beat: 0.0,
            bass: 0.0,
            energy: 0.0,
            pulses: [0.0; PULSES],
        }
    }
}

impl DisplayFrame {
    pub fn bars(&self) -> &[f32] {
        &self.bars
    }

    /// Time-smoothed two-pole contour envelope for flowing line, fill, ring and halo styles.
    pub fn curve(&self) -> &[f32] {
        &self.curve
    }

    pub fn peaks(&self) -> &[f32] {
        &self.peaks
    }

    pub fn wave(&self) -> &[f32] {
        &self.wave
    }

    pub(super) fn wave_mid(&self) -> &[f32] {
        &self.wave_mid
    }

    pub(super) fn wave_echo(&self) -> &[f32] {
        &self.wave_echo
    }

    pub(super) fn pulses(&self) -> &[f32] {
        &self.pulses
    }

    /// Beat pulse in 0..=1: jumps on the analyzer's beat and falls in about 0.35 s.
    pub fn beat(&self) -> f32 {
        self.beat
    }

    /// Smoothed mean of the lowest bands, in 0..=1.
    pub fn bass(&self) -> f32 {
        self.bass
    }

    /// Smoothed overall energy, in 0..=1.
    pub fn energy(&self) -> f32 {
        self.energy
    }

    /// Oldest column first, bass at index zero.
    pub fn column(&self, index: usize) -> &[f32] {
        &self.history[(self.head + index % COLUMNS) % COLUMNS]
    }

    pub(super) fn ridge_time(&self) -> (usize, f32) {
        (self.history_number, self.history_elapsed / self.history_period)
    }

    pub(super) fn halo_layer(&self, layer: usize) -> [f32; BINS] {
        if layer == 0 {
            return self.curve;
        }
        let start = (self.halo_head + HALO_SAMPLES - layer * HALO_LAG) % HALO_SAMPLES;
        let a = &self.halo[start];
        let b = &self.halo[(start + 1) % HALO_SAMPLES];
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * self.halo_fraction)
    }

    fn record_halo(&mut self, before: &[f32; BINS], dt: f32, reduced: bool) {
        if reduced {
            // No expanding motion or backlog to replay when motion is re-enabled.
            self.halo.fill(self.curve);
            self.halo_fraction = 0.0;
            return;
        }
        // Interpolate between display frames in both directions: sample the
        // trail at 60 Hz, then sample that trail at the display's actual rate.
        let ticks = (dt * HALO_RATE).min(HALO_SAMPLES as f32);
        let mut offset = 1.0 - self.halo_fraction;
        self.halo_fraction += ticks;
        while self.halo_fraction >= 1.0 {
            self.halo_fraction -= 1.0;
            self.halo_head = (self.halo_head + 1) % HALO_SAMPLES;
            let part = (offset / ticks).min(1.0);
            self.halo[self.halo_head] = std::array::from_fn(|i| before[i] + (self.curve[i] - before[i]) * part);
            offset += 1.0;
        }
    }

    /// Advance by seconds, returning whether there is still a tail to paint if playback stops.
    pub fn advance(&mut self, sound: Option<&Frame>, seconds: f32, reduced: bool) -> bool {
        self.advance_with_wave(sound, None, seconds, reduced)
    }

    pub(super) fn advance_with_wave(
        &mut self,
        sound: Option<&Frame>,
        steady: Option<&[f32; BINS]>,
        seconds: f32,
        reduced: bool,
    ) -> bool {
        let dt = seconds.clamp(0.0, 1.0);
        let previous_curve = self.curve;
        let attack = 1.0 - (-dt / if reduced { 0.65 } else { 0.025 }).exp();
        let release = dt / if reduced { 1.0 } else { 0.46 };
        let mut moving = false;
        let filter = |attack, release| Envelope::new(dt, attack, release);
        let stop = |tau| filter(tau, tau);
        // Coefficients depend on frame time, never on the band. Compute them once for all 128.
        let [curve_in, curve_out, wave_in, wave_out, mid, echo] = match (sound.is_some(), reduced) {
            (true, false) => [
                filter(CURVE_ATTACK_IN_TAU, CURVE_RELEASE_IN_TAU),
                filter(CURVE_ATTACK_OUT_TAU, CURVE_RELEASE_OUT_TAU),
                filter(WAVE_ATTACK_IN_TAU, WAVE_RELEASE_IN_TAU),
                filter(WAVE_ATTACK_OUT_TAU, WAVE_RELEASE_OUT_TAU),
                filter(WAVE_MID_ATTACK_TAU, WAVE_MID_RELEASE_TAU),
                filter(WAVE_ECHO_ATTACK_TAU, WAVE_ECHO_RELEASE_TAU),
            ],
            (true, true) => [
                filter(CURVE_ATTACK_IN_REDUCED_TAU, CURVE_RELEASE_IN_REDUCED_TAU),
                filter(CURVE_ATTACK_OUT_REDUCED_TAU, CURVE_RELEASE_OUT_REDUCED_TAU),
                filter(WAVE_ATTACK_IN_REDUCED_TAU, WAVE_RELEASE_IN_REDUCED_TAU),
                filter(WAVE_ATTACK_OUT_REDUCED_TAU, WAVE_RELEASE_OUT_REDUCED_TAU),
                filter(WAVE_MID_ATTACK_REDUCED_TAU, WAVE_MID_RELEASE_REDUCED_TAU),
                filter(WAVE_ECHO_ATTACK_REDUCED_TAU, WAVE_ECHO_RELEASE_REDUCED_TAU),
            ],
            (false, false) => [
                stop(CURVE_STOP_IN_TAU),
                stop(CURVE_STOP_OUT_TAU),
                stop(WAVE_STOP_IN_TAU),
                stop(WAVE_STOP_OUT_TAU),
                stop(WAVE_STOP_MID_TAU),
                stop(WAVE_STOP_ECHO_TAU),
            ],
            (false, true) => [
                stop(CURVE_STOP_IN_REDUCED_TAU),
                stop(CURVE_STOP_OUT_REDUCED_TAU),
                stop(WAVE_STOP_IN_REDUCED_TAU),
                stop(WAVE_STOP_OUT_REDUCED_TAU),
                stop(WAVE_STOP_MID_REDUCED_TAU),
                stop(WAVE_STOP_ECHO_REDUCED_TAU),
            ],
        };

        for i in 0..BINS {
            let target = sound.map_or(0.0, |f| clamp01(sample(&f.bars, i, 0.0)));
            let bar = &mut self.bars[i];
            if target > *bar {
                *bar += (target - *bar) * attack;
                self.bar_vel[i] = 0.0;
            } else if reduced {
                *bar = (*bar - release).max(target);
                self.bar_vel[i] = 0.0;
            } else {
                let vel = (self.bar_vel[i].max(BAR_V0)) + BAR_GRAVITY * dt;
                let next = (*bar - vel * dt).max(target);
                if next <= target {
                    self.bar_vel[i] = 0.0;
                } else {
                    self.bar_vel[i] = vel;
                }
                *bar = next;
            }

            self.curve_in[i] = curve_in.apply(self.curve_in[i], target);
            self.curve[i] = curve_out.apply(self.curve[i], self.curve_in[i]);

            if reduced || *bar >= self.peaks[i] {
                self.peaks[i] = *bar;
                self.peak_vel[i] = 0.0;
            } else {
                let vel = (self.peak_vel[i].max(PEAK_V0)) + PEAK_GRAVITY * dt;
                let next = (self.peaks[i] - vel * dt).max(*bar);
                if next <= *bar {
                    self.peak_vel[i] = 0.0;
                } else {
                    self.peak_vel[i] = vel;
                }
                self.peaks[i] = next;
            }

            let target_wave = match (sound, steady) {
                (Some(_), Some(buf)) => buf[i].clamp(-1.0, 1.0),
                (Some(f), None) => (sample(&f.wave, i, 0.5) * 2.0 - 1.0).clamp(-1.0, 1.0),
                (None, _) => 0.0,
            };
            self.wave_target[i] = wave_in.apply(self.wave_target[i], target_wave);
            self.wave[i] = wave_out.apply(self.wave[i], self.wave_target[i]);
            self.wave_mid[i] = mid.apply(self.wave_mid[i], self.wave[i]);
            moving |= self.peaks[i] > 0.0
                || self.curve[i] > 0.0
                || self.curve_in[i] > 0.0
                || self.wave_target[i].abs() > 0.0
                || self.wave[i].abs() > 0.0
                || self.wave_mid[i].abs() > 0.0;
        }

        // Delayed echo buffer for the third wave layer, interpolated between slots.
        if sound.is_some() {
            self.wave_elapsed += dt;
            if self.wave_elapsed >= WAVE_STEP {
                self.wave_elapsed %= WAVE_STEP;
                self.wave_delay[self.wave_head] = self.wave_mid;
                self.wave_head = (self.wave_head + 1) % WAVE_DELAY;
            }
            let next_head = (self.wave_head + 1) % WAVE_DELAY;
            let frac = (self.wave_elapsed / WAVE_STEP).clamp(0.0, 1.0);
            for i in 0..BINS {
                let a = self.wave_delay[self.wave_head][i];
                let b = self.wave_delay[next_head][i];
                let delayed = a + (b - a) * frac;
                self.wave_echo[i] = echo.apply(self.wave_echo[i], delayed);
                moving |= self.wave_echo[i].abs() > 0.0;
            }
        } else {
            self.wave_elapsed = 0.0;
            let mut any_echo = false;
            for sample in &mut self.wave_echo {
                *sample = echo.apply(*sample, 0.0);
                any_echo |= *sample != 0.0;
            }
            if !any_echo {
                for slot in &mut self.wave_delay {
                    slot.fill(0.0);
                }
            }
            moving |= any_echo;
        }

        self.record_halo(&previous_curve, dt, reduced);

        // Beat envelope and expanding burst rings.
        let raw_beat = sound.map_or(0.0, |f| clamp01(f.beat));
        let beat_edge = sound.is_some() && raw_beat > self.prev_beat + 0.05;
        self.prev_beat = raw_beat;
        let beat_decay = dt / if reduced { BEAT_FALL_REDUCED } else { BEAT_FALL };
        if beat_edge {
            let cap = if reduced { 0.35 } else { 1.0 };
            self.beat = self.beat.max(raw_beat * cap);
            if !reduced {
                let slot = self.pulses.iter().position(|&p| p == 0.0).unwrap_or_else(|| {
                    let mut oldest = 0;
                    for idx in 1..PULSES {
                        if self.pulses[idx] > self.pulses[oldest] {
                            oldest = idx;
                        }
                    }
                    oldest
                });
                self.pulses[slot] = 0.001;
            }
        } else {
            self.beat = (self.beat - beat_decay).max(0.0);
            if self.beat < REST_EPS {
                self.beat = 0.0;
            }
        }
        moving |= self.beat > 0.0;

        if reduced {
            self.pulses.fill(0.0);
        }
        for pulse in &mut self.pulses {
            if *pulse > 0.0 {
                *pulse += dt / PULSE_LIFE;
                if *pulse >= 1.0 {
                    *pulse = 0.0;
                } else {
                    moving = true;
                }
            }
        }

        // Smoothed bass mean of the lowest bands, and overall energy.
        let bass_target = sound.map_or(0.0, |f| {
            let mut sum = 0.0;
            for i in 0..BASS_BINS {
                sum += clamp01(sample(&f.bars, i, 0.0));
            }
            sum / BASS_BINS as f32
        });
        let energy_target = sound.map_or(0.0, |f| {
            if f.level > 0.0 {
                clamp01(f.level)
            } else {
                let mut sum = 0.0;
                for i in 0..BINS {
                    sum += clamp01(sample(&f.bars, i, 0.0));
                }
                sum / BINS as f32
            }
        });
        self.bass = smooth_toward(
            self.bass,
            bass_target,
            dt,
            if reduced { 0.7 } else { 0.06 },
            if reduced { 0.35 } else { 0.18 },
        );
        self.energy = smooth_toward(
            self.energy,
            energy_target,
            dt,
            if reduced { 0.7 } else { 0.08 },
            if reduced { 0.35 } else { 0.22 },
        );
        moving |= self.bass > 0.0 || self.energy > 0.0;

        if sound.is_some() {
            // The spectrogram resets its timer every column. Keep the angle
            // continuous across columns and bounded during long sessions.
            if !reduced {
                self.rotation = (self.rotation + dt * SPIN_RADIANS_PER_SECOND) % std::f32::consts::TAU;
            }
            self.history_elapsed += dt;
            let period = if reduced { 0.32 } else { 0.05 };
            self.history_period = period;
            if self.history_elapsed >= period || self.history_gain == 0.0 {
                self.history_elapsed %= period;
                for (row, value) in self.history[self.head].iter_mut().enumerate() {
                    *value = band(&self.bars, row, ROWS);
                }
                self.head = (self.head + 1) % COLUMNS;
                self.history_number = self.history_number.wrapping_add(1);
            }
            self.history_gain = (self.history_gain + attack).min(1.0);
        } else if self.history_gain > 0.0 {
            self.history_gain = (self.history_gain - release).max(0.0);
            if self.history_gain == 0.0 {
                self.history.fill([0.0; ROWS]);
                self.halo.fill([0.0; BINS]);
                self.halo_fraction = 0.0;
                self.history_elapsed = 0.0;
            }
        }
        moving || self.history_gain > 0.0
    }
}

#[cfg(test)]
mod halo_tests {
    use super::*;

    #[test]
    fn six_filled_layers_at_fifty_millisecond_intervals() {
        for hz in [30, 60, 90, 120] {
            let mut frame = DisplayFrame::default();
            for tick in 1..=hz {
                let previous = frame.curve;
                frame.curve.fill(tick as f32 / hz as f32);
                frame.record_halo(&previous, 1.0 / hz as f32, false);
            }
            for (layer, expected) in [1.0, 0.95, 0.9, 0.85, 0.8, 0.75].into_iter().enumerate() {
                let actual = frame.halo_layer(layer)[0];
                assert!((actual - expected).abs() < 0.0001, "{hz} Hz, layer {layer}: {actual}");
            }
            let before = frame.curve;
            frame.curve.fill(0.3);
            frame.record_halo(&before, 0.025, true);
            for layer in 0..HALO_LAYERS {
                assert_eq!(frame.halo_layer(layer), frame.curve);
            }
        }
    }
}

fn clamp01(value: f32) -> f32 {
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
}

struct Envelope {
    attack: f32,
    release: f32,
}

impl Envelope {
    fn new(dt: f32, attack: f32, release: f32) -> Self {
        Self {
            attack: 1.0 - (-dt / attack).exp(),
            release: 1.0 - (-dt / release).exp(),
        }
    }

    fn apply(&self, current: f32, target: f32) -> f32 {
        let amount = if target.abs() > current.abs() {
            self.attack
        } else {
            self.release
        };
        let next = current + (target - current) * amount;
        if target == 0.0 && next.abs() < REST_EPS {
            0.0
        } else {
            next
        }
    }
}

fn smooth_toward(current: f32, target: f32, dt: f32, attack_tau: f32, release_tau: f32) -> f32 {
    Envelope::new(dt, attack_tau, release_tau).apply(current, target)
}

fn sample(values: &[f32], index: usize, rest: f32) -> f32 {
    values.get(index * values.len() / BINS).copied().unwrap_or(rest)
}

/// Keep narrow peaks when several source bins land in the same pixel column.
pub(super) fn band(values: &[f32], index: usize, count: usize) -> f32 {
    let start = index * values.len() / count;
    let end = ((index + 1) * values.len() / count).max(start + 1);
    values[start..end].iter().copied().fold(0.0, f32::max)
}

/// Blend average and peak energy when merging bins so flowing curves stay smooth without losing hits.
pub(super) fn smooth_band(values: &[f32], index: usize, count: usize) -> f32 {
    let start = index * values.len() / count;
    let end = ((index + 1) * values.len() / count).max(start + 1);
    let slice = &values[start..end];
    let mut max = 0.0_f32;
    let mut sum = 0.0_f32;
    for &v in slice {
        max = max.max(v);
        sum += v;
    }
    0.5 * (max + sum / slice.len() as f32)
}

struct Shared {
    display: DisplayFrame,
    analyzer: Option<Analyzer>,
    target: Frame,
    live: bool,
    samples: Vec<f32>,
    wave_buf: [f32; BINS],
    wave_peak: f32,
    rate: u32,
    last_ms: Option<u64>,
    analyzed_ms: Option<u64>,
    next_sample: u64,
    fresh: bool,
    animate: bool,
    requested: Vec<EntityId>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            display: DisplayFrame::default(),
            analyzer: None,
            target: Frame::default(),
            live: false,
            samples: Vec::new(),
            wave_buf: [0.0; BINS],
            wave_peak: 0.0,
            rate: 0,
            last_ms: None,
            analyzed_ms: None,
            next_sample: 0,
            fresh: false,
            animate: false,
            requested: Vec::new(),
        }
    }
}

impl Global for Shared {}

impl Shared {
    fn read(&mut self, engine: &dyn EngineApi, reduced: bool) {
        let now = engine.mono_ms();
        let dt = self.last_ms.replace(now).map_or(1.0 / 60.0, |last| {
            (now.saturating_sub(last) as f32 * 0.001).clamp(0.001, 0.1)
        });
        let playing = engine.slices().playback.borrow().status == PlayStatus::Playing;
        // At high refresh rates keep drawing every frame, but reuse the last FFT between
        // samples. Pausing must stop reading the tap immediately, even within that interval.
        let interval = if reduced { 40 } else { 16 };
        if !playing {
            self.live = false;
        } else if !self.live || now >= self.next_sample {
            // Carry a partial frame forward on displays whose refresh period does not divide 16 ms.
            let late = now.saturating_sub(self.next_sample);
            let delay = if self.live && late < interval {
                interval - late
            } else {
                interval
            };
            self.next_sample = now.saturating_add(delay);
            self.live = self.analyze(engine, now, dt);
        }
        let sound = self.live.then_some(&self.target);
        let steady = if self.live {
            Some(&self.wave_buf)
        } else {
            wave::decay_peak(&mut self.wave_peak, dt);
            None
        };
        let tail = self.display.advance_with_wave(sound, steady, dt, reduced);
        self.animate = self.live || tail;
    }

    fn analyze(&mut self, engine: &dyn EngineApi, now: u64, dt: f32) -> bool {
        if let Some(tap) = engine.tap() {
            self.samples.resize(SAMPLES, 0.0);
            let info = tap.latest(&mut self.samples);
            let n = (info.written as usize).min(SAMPLES);
            let live = info.playing && info.sample_rate_hz > 0 && n > 0;
            // Don't let the automatic gain in the DSP promote a silent recording's noise floor.
            if live && self.samples[..n].iter().any(|s| s.is_finite() && s.abs() > 0.00003) {
                if self.rate != info.sample_rate_hz {
                    self.rate = info.sample_rate_hz;
                    self.analyzer = Some(Analyzer::new(self.rate, BINS));
                }
                self.samples[n..].fill(0.0);
                if n < SAMPLES {
                    self.samples.rotate_right(SAMPLES - n);
                }
                // The analyzer's reference and release must also age while the canvas is asleep.
                let elapsed = self
                    .analyzed_ms
                    .replace(now)
                    .map_or(dt, |last| (now.saturating_sub(last) as f32 * 0.001).clamp(0.001, 2.0));
                wave::steady_wave(
                    &self.samples[SAMPLES - n..],
                    &mut self.wave_peak,
                    elapsed,
                    &mut self.wave_buf,
                );
                if let Some(analyzer) = &mut self.analyzer {
                    let frame = analyzer.frame(&self.samples, elapsed);
                    // The steady waveform lives in wave_buf. Only retain what the envelopes use.
                    self.target.bars.clone_from(&frame.bars);
                    self.target.level = frame.level;
                    self.target.beat = frame.beat;
                    return true;
                }
            }
        }
        false
    }
}

// A dormant canvas wakes on playback or window visibility instead of polling a timer.
// GPUI drops this state (and both subscriptions) when its parent stops drawing the canvas.
struct Wake {
    _visibility: Subscription,
    _playback: Option<Task<()>>,
}

fn sleep(window: &mut Window, cx: &mut App) {
    let Some(ui) = UiCx::shared(cx) else { return };
    let engine = ui.engine.clone();
    let visible = window.is_visible();
    let _wake = window.use_keyed_state::<Wake>(("spectrum-wake", usize::from(visible)), cx, |window, cx| {
        let visibility = cx.observe_window_visibility(window, |_: &mut Wake, visible, _, cx| {
            if visible.is_visible() {
                cx.notify();
            }
        });
        if !visible {
            return Wake {
                _visibility: visibility,
                _playback: None,
            };
        }
        let mut receiver = engine.slices().playback.clone();
        drop(receiver.borrow_and_update());
        let playback = cx.spawn(async move |state, cx| {
            while receiver.changed().await.is_ok() {
                if receiver.borrow_and_update().status == PlayStatus::Playing
                    && state.update(cx, |_, cx| cx.notify()).is_err()
                {
                    break;
                }
            }
        });
        Wake {
            _visibility: visibility,
            _playback: Some(playback),
        }
    });
}

pub(super) fn bass(cx: &App) -> f32 {
    cx.try_global::<Shared>().map_or(0.0, |s| s.display.bass())
}

/// One still illustration shared by all inactive chooser tiles. No tap or wake subscriptions.
pub(super) fn example() -> &'static DisplayFrame {
    static EXAMPLE: std::sync::LazyLock<DisplayFrame> = std::sync::LazyLock::new(|| {
        let mut frame = DisplayFrame::default();
        let mut sample = Frame {
            bars: vec![0.; BINS],
            wave: vec![0.5; BINS],
            ..Frame::default()
        };
        for step in 0..COLUMNS {
            let phase = step as f32 * 0.13;
            for i in 0..BINS {
                let x = i as f32 / BINS as f32;
                sample.bars[i] = 0.12 + 0.70 * (x * 8.0 + phase).sin().powi(4);
                sample.wave[i] = 0.5 + 0.45 * (x * 17.0 + phase).sin();
            }
            frame.advance(Some(&sample), 0.055, false);
        }
        frame
    });
    &EXAMPLE
}

pub(super) fn current<'a>(window: &mut Window, cx: &'a mut App) -> Option<&'a DisplayFrame> {
    if !window.is_visible() {
        sleep(window, cx);
        return None;
    }
    // GPUI drains deferred effects after the draw. All the canvases painted during it see
    // precisely the same snapshot, even when the millisecond clock ticks between tiles.
    if !cx.try_global::<Shared>().is_some_and(|s| s.fresh) {
        let reduced = !crate::motion::Category::Visualizer.enabled(cx);
        let engine = UiCx::shared(cx).map(|ui| ui.engine.clone());
        let shared = cx.default_global::<Shared>();
        if let Some(engine) = engine {
            shared.read(engine.as_ref(), reduced);
        } else {
            shared.animate = shared.display.advance(None, 0.1, reduced);
        }
        shared.fresh = true;
        cx.defer(|cx| {
            let shared = cx.global_mut::<Shared>();
            shared.fresh = false;
            shared.requested.clear();
        });
    }
    let shared = cx.global_mut::<Shared>();
    if shared.animate {
        let view = window.current_view();
        if !shared.requested.contains(&view) {
            window.request_animation_frame();
            shared.requested.push(view);
        }
    } else {
        sleep(window, cx);
    }
    Some(&cx.global::<Shared>().display)
}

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
        let attack = 1.0 - (-dt / if reduced { 0.65 } else { 0.025 }).exp();
        let release = dt / if reduced { 1.0 } else { 0.46 };
        let mut moving = false;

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

            if sound.is_none() {
                let (in_tau, out_tau) = if reduced {
                    (CURVE_STOP_IN_REDUCED_TAU, CURVE_STOP_OUT_REDUCED_TAU)
                } else {
                    (CURVE_STOP_IN_TAU, CURVE_STOP_OUT_TAU)
                };
                self.curve_in[i] = smooth_toward(self.curve_in[i], 0.0, dt, in_tau, in_tau);
                self.curve[i] = smooth_toward(self.curve[i], self.curve_in[i], dt, out_tau, out_tau);
            } else {
                let (in_atk, in_rel, out_atk, out_rel) = if reduced {
                    (
                        CURVE_ATTACK_IN_REDUCED_TAU,
                        CURVE_RELEASE_IN_REDUCED_TAU,
                        CURVE_ATTACK_OUT_REDUCED_TAU,
                        CURVE_RELEASE_OUT_REDUCED_TAU,
                    )
                } else {
                    (
                        CURVE_ATTACK_IN_TAU,
                        CURVE_RELEASE_IN_TAU,
                        CURVE_ATTACK_OUT_TAU,
                        CURVE_RELEASE_OUT_TAU,
                    )
                };
                self.curve_in[i] = smooth_toward(self.curve_in[i], target, dt, in_atk, in_rel);
                self.curve[i] = smooth_toward(self.curve[i], self.curve_in[i], dt, out_atk, out_rel);
            }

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
            if sound.is_none() {
                let (in_tau, out_tau, mid_tau) = if reduced {
                    (
                        WAVE_STOP_IN_REDUCED_TAU,
                        WAVE_STOP_OUT_REDUCED_TAU,
                        WAVE_STOP_MID_REDUCED_TAU,
                    )
                } else {
                    (WAVE_STOP_IN_TAU, WAVE_STOP_OUT_TAU, WAVE_STOP_MID_TAU)
                };
                self.wave_target[i] = smooth_signed_toward(self.wave_target[i], 0.0, dt, in_tau, in_tau);
                self.wave[i] = smooth_signed_toward(self.wave[i], self.wave_target[i], dt, out_tau, out_tau);
                self.wave_mid[i] = smooth_signed_toward(self.wave_mid[i], self.wave[i], dt, mid_tau, mid_tau);
            } else {
                let (in_atk, in_rel, out_atk, out_rel, mid_atk, mid_rel) = if reduced {
                    (
                        WAVE_ATTACK_IN_REDUCED_TAU,
                        WAVE_RELEASE_IN_REDUCED_TAU,
                        WAVE_ATTACK_OUT_REDUCED_TAU,
                        WAVE_RELEASE_OUT_REDUCED_TAU,
                        WAVE_MID_ATTACK_REDUCED_TAU,
                        WAVE_MID_RELEASE_REDUCED_TAU,
                    )
                } else {
                    (
                        WAVE_ATTACK_IN_TAU,
                        WAVE_RELEASE_IN_TAU,
                        WAVE_ATTACK_OUT_TAU,
                        WAVE_RELEASE_OUT_TAU,
                        WAVE_MID_ATTACK_TAU,
                        WAVE_MID_RELEASE_TAU,
                    )
                };
                self.wave_target[i] = smooth_signed_toward(self.wave_target[i], target_wave, dt, in_atk, in_rel);
                self.wave[i] = smooth_signed_toward(self.wave[i], self.wave_target[i], dt, out_atk, out_rel);
                self.wave_mid[i] = smooth_signed_toward(self.wave_mid[i], self.wave[i], dt, mid_atk, mid_rel);
            }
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
            let (echo_atk, echo_rel) = if reduced {
                (WAVE_ECHO_ATTACK_REDUCED_TAU, WAVE_ECHO_RELEASE_REDUCED_TAU)
            } else {
                (WAVE_ECHO_ATTACK_TAU, WAVE_ECHO_RELEASE_TAU)
            };
            for i in 0..BINS {
                let a = self.wave_delay[self.wave_head][i];
                let b = self.wave_delay[next_head][i];
                let delayed = a + (b - a) * frac;
                self.wave_echo[i] = smooth_signed_toward(self.wave_echo[i], delayed, dt, echo_atk, echo_rel);
                moving |= self.wave_echo[i].abs() > 0.0;
            }
        } else {
            self.wave_elapsed = 0.0;
            let echo_tau = if reduced {
                WAVE_STOP_ECHO_REDUCED_TAU
            } else {
                WAVE_STOP_ECHO_TAU
            };
            let mut any_echo = false;
            for echo in &mut self.wave_echo {
                *echo = smooth_signed_toward(*echo, 0.0, dt, echo_tau, echo_tau);
                any_echo |= *echo != 0.0;
            }
            if !any_echo {
                for slot in &mut self.wave_delay {
                    slot.fill(0.0);
                }
            }
            moving |= any_echo;
        }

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
            if self.history_elapsed >= period || self.history_gain == 0.0 {
                self.history_elapsed %= period;
                for (row, value) in self.history[self.head].iter_mut().enumerate() {
                    *value = band(&self.bars, row, ROWS);
                }
                self.head = (self.head + 1) % COLUMNS;
            }
            self.history_gain = (self.history_gain + attack).min(1.0);
        } else if self.history_gain > 0.0 {
            self.history_gain = (self.history_gain - release).max(0.0);
            if self.history_gain == 0.0 {
                self.history.fill([0.0; ROWS]);
            }
        }
        moving || self.history_gain > 0.0
    }
}

fn clamp01(value: f32) -> f32 {
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
}

fn smooth_toward(current: f32, target: f32, dt: f32, attack_tau: f32, release_tau: f32) -> f32 {
    if dt <= 0.0 {
        return current;
    }
    if target > current {
        let a = 1.0 - (-dt / attack_tau).exp();
        current + (target - current) * a
    } else {
        let r = 1.0 - (-dt / release_tau).exp();
        let next = current + (target - current) * r;
        if target == 0.0 && next < REST_EPS { 0.0 } else { next }
    }
}

fn smooth_signed_toward(current: f32, target: f32, dt: f32, attack_tau: f32, release_tau: f32) -> f32 {
    if dt <= 0.0 {
        return current;
    }
    let tau = if target.abs() > current.abs() {
        attack_tau
    } else {
        release_tau
    };
    let k = 1.0 - (-dt / tau).exp();
    let next = current + (target - current) * k;
    if target == 0.0 && next.abs() < REST_EPS {
        0.0
    } else {
        next
    }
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
    samples: Vec<f32>,
    wave_buf: [f32; BINS],
    wave_peak: f32,
    rate: u32,
    last_ms: Option<u64>,
    analyzed_ms: Option<u64>,
    fresh: bool,
    animate: bool,
    requested: Vec<EntityId>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            display: DisplayFrame::default(),
            analyzer: None,
            samples: Vec::new(),
            wave_buf: [0.0; BINS],
            wave_peak: 0.0,
            rate: 0,
            last_ms: None,
            analyzed_ms: None,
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
        let sound = if playing && let Some(tap) = engine.tap() {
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
                    dt,
                    &mut self.wave_buf,
                );
                self.analyzer
                    .as_mut()
                    .map(|analyzer| analyzer.frame(&self.samples, elapsed))
            } else {
                None
            }
        } else {
            None
        };
        let live = sound.is_some();
        let steady = if live {
            Some(&self.wave_buf)
        } else {
            wave::decay_peak(&mut self.wave_peak, dt);
            None
        };
        let tail = self.display.advance_with_wave(sound, steady, dt, reduced);
        self.animate = live || tail;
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

//! The tap contains a rolling snapshot. Read a complete bass window so repeated samples never
//! get spliced onto the end of the previous frame, even if the display missed a refresh.

use au_contracts::engine::{EngineApi, PlayStatus};
use au_dsp::spectrum::{Analyzer, Frame};
use gpui_kit::{App, EntityId, Global, Subscription, Task, Window};

use crate::UiCx;

const BINS: usize = 128;
const SAMPLES: usize = 4096;
pub(super) const COLUMNS: usize = 48;
pub(super) const ROWS: usize = 20;

/// The envelope, falling peak markers and short frequency history shared by every style.
/// Wave samples here are signed about zero, unlike the analyzer's 0.5 centre line.
pub struct DisplayFrame {
    bars: [f32; BINS],
    peaks: [f32; BINS],
    wave: [f32; BINS],
    history: [[f32; ROWS]; COLUMNS],
    head: usize,
    elapsed: f32,
    pub(super) history_gain: f32,
}

impl Default for DisplayFrame {
    fn default() -> Self {
        Self {
            bars: [0.0; BINS],
            peaks: [0.0; BINS],
            wave: [0.0; BINS],
            history: [[0.0; ROWS]; COLUMNS],
            head: 0,
            elapsed: 0.0,
            history_gain: 0.0,
        }
    }
}

impl DisplayFrame {
    pub fn bars(&self) -> &[f32] {
        &self.bars
    }

    pub fn peaks(&self) -> &[f32] {
        &self.peaks
    }

    pub fn wave(&self) -> &[f32] {
        &self.wave
    }

    /// Oldest column first, bass at index zero.
    pub fn column(&self, index: usize) -> &[f32] {
        &self.history[(self.head + index % COLUMNS) % COLUMNS]
    }

    /// Advance by seconds, returning whether there is still a tail to paint if playback stops.
    pub fn advance(&mut self, sound: Option<&Frame>, seconds: f32, reduced: bool) -> bool {
        let dt = seconds.clamp(0.0, 1.0);
        let attack = 1.0 - (-dt / if reduced { 0.65 } else { 0.025 }).exp();
        let release = dt / if reduced { 1.0 } else { 0.46 };
        let mut moving = false;
        for i in 0..BINS {
            let target = sound.map_or(0.0, |f| sample(&f.bars, i, 0.0));
            let bar = &mut self.bars[i];
            if target > *bar {
                *bar += (target - *bar) * attack;
            } else {
                *bar = (*bar - release).max(target);
            }
            self.peaks[i] = if reduced {
                *bar
            } else {
                (self.peaks[i] - dt * 1.16).max(*bar)
            };

            let wave = &mut self.wave[i];
            let target = sound.map_or(0.0, |f| sample(&f.wave, i, 0.5) * 2.0 - 1.0);
            if target == 0.0 {
                *wave = wave.signum() * (wave.abs() - release).max(0.0);
            } else {
                *wave += (target - *wave) * attack;
            }
            moving |= self.peaks[i] > 0.0 || wave.abs() > 0.0;
        }

        if sound.is_some() {
            self.elapsed += dt;
            let period = if reduced { 0.32 } else { 0.05 };
            if self.elapsed >= period || self.history_gain == 0.0 {
                self.elapsed %= period;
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

fn sample(values: &[f32], index: usize, rest: f32) -> f32 {
    values.get(index * values.len() / BINS).copied().unwrap_or(rest)
}

/// Keep narrow peaks when several source bins land in the same pixel column.
pub(super) fn band(values: &[f32], index: usize, count: usize) -> f32 {
    let start = index * values.len() / count;
    let end = ((index + 1) * values.len() / count).max(start + 1);
    values[start..end].iter().copied().fold(0.0, f32::max)
}

#[derive(Default)]
struct Shared {
    display: DisplayFrame,
    analyzer: Option<Analyzer>,
    samples: Vec<f32>,
    rate: u32,
    last_ms: Option<u64>,
    analyzed_ms: Option<u64>,
    fresh: bool,
    animate: bool,
    requested: Vec<EntityId>,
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
        let tail = self.display.advance(sound, dt, reduced);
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

pub(super) fn current<'a>(window: &mut Window, cx: &'a mut App) -> Option<&'a DisplayFrame> {
    if !window.is_visible() {
        sleep(window, cx);
        return None;
    }
    // GPUI drains deferred effects after the draw. All the canvases painted during it see
    // precisely the same snapshot, even when the millisecond clock ticks between tiles.
    if !cx.try_global::<Shared>().is_some_and(|s| s.fresh) {
        let reduced = cx.reduce_motion();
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

//! The sound page and its settings entry share one editor.

mod controls;
mod graph;
mod profiles;

use std::time::Duration;

use au_contracts::audio::{DspSettings, EqCurve};
use au_contracts::engine::{Intent, PlaybackIntent, PlaybackSlice};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{SliderEvent, SliderState, field_state, slider_state};
use au_ui_kit::{Control, Registry, SettingRow, SettingsPage, UiCx, follow, follow_when};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AnyView, App, AppContext as _, Context, Entity, FocusHandle, Subscription, Task, Window};

use self::graph::Drag;
pub use self::graph::response_plot;
use self::profiles::Form;

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Sound, open);
    reg.settings(SettingsPage {
        id: "sound",
        title: "sound.title",
        icon: "tuning-square",
        order: 30,
        rows: vec![SettingRow {
            label: "sound.equalizer",
            help: "sound.help",
            control: Control::Custom(open),
        }],
    });
}

struct Sound {
    ui: UiCx,
    embedded: bool,
    previous: DspSettings,
    output: Option<String>,
    enabled: bool,
    curve: EqCurve,
    drag: Option<Drag>,
    handles: [FocusHandle; 10],
    compare: FocusHandle,
    original_volume: Option<f32>,
    gain: Entity<SliderState>,
    crossfade: Entity<SliderState>,
    untagged: Entity<SliderState>,
    untagged_db: f32,
    balance: Entity<SliderState>,
    speed: Entity<SliderState>,
    pitch: Entity<SliderState>,
    crossfade_ms: u32,
    pan: f32,
    tempo: f32,
    semitones: f32,
    pending: Option<PlaybackIntent>,
    tick: Option<Task<()>>,
    input: Entity<InputState>,
    form: Option<Form>,
    search: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

fn open(route: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let play = ui.engine.slices().playback.borrow().clone();
    let dsp = &play.dsp;
    let curve = dsp.eq.clone().unwrap_or_else(EqCurve::flat);
    let gain = slider_state(-15.0, 15.0, curve.preamp_db, cx);
    let crossfade = slider_state(0.0, 12_000.0, dsp.crossfade_ms as f32, cx);
    let untagged = slider_state(-15.0, 15.0, dsp.untagged_db, cx);
    let balance = slider_state(-1.0, 1.0, dsp.balance, cx);
    let speed = slider_state(-1.0, 1.0, dsp.speed.log2(), cx);
    let pitch = slider_state(-12.0, 12.0, dsp.pitch_semitones, cx);
    let input = field_state("", window, cx);
    cx.new(|cx: &mut Context<Sound>| {
        let compare = cx.focus_handle().tab_stop(true);
        let subscriptions = vec![
            cx.subscribe(&gain, |view, _, event: &SliderEvent, cx| {
                let db = (value(event) * 10.0).round() / 10.0;
                if db != view.curve.preamp_db {
                    view.curve.preamp_db = db;
                    view.edit(true, cx);
                }
            }),
            cx.subscribe(&crossfade, |view, _, event: &SliderEvent, cx| {
                let ms = (value(event) / 100.0).round() as u32 * 100;
                if ms != view.crossfade_ms {
                    view.crossfade_ms = ms;
                    view.send(PlaybackIntent::SetCrossfade { ms }, true, cx);
                }
            }),
            cx.subscribe(&untagged, |view, _, event: &SliderEvent, cx| {
                let db = (value(event) * 10.).round() / 10.;
                if db != view.untagged_db {
                    view.untagged_db = db;
                    view.send(PlaybackIntent::SetUntaggedGain { db }, true, cx);
                }
            }),
            cx.subscribe(&balance, |view, _, event: &SliderEvent, cx| {
                let value = (value(event) * 100.0).round() / 100.0;
                if value != view.pan {
                    view.pan = value;
                    view.send(PlaybackIntent::SetBalance { value }, true, cx);
                }
            }),
            cx.subscribe(&speed, |view, _, event: &SliderEvent, cx| {
                let value = tempo(value(event));
                if value != view.tempo {
                    view.tempo = value;
                    view.send(PlaybackIntent::SetSpeed { value }, true, cx);
                }
            }),
            cx.subscribe(&pitch, |view, _, event: &SliderEvent, cx| {
                let semitones = value(event).round();
                if semitones != view.semitones {
                    view.semitones = semitones;
                    view.send(PlaybackIntent::SetPitch { semitones }, true, cx);
                }
            }),
            cx.subscribe(&input, |view, _, event: &InputEvent, cx| match event {
                InputEvent::Change => view.input_changed(cx),
                InputEvent::PressEnter { .. } => view.submit(cx),
                _ => {}
            }),
            cx.on_blur(&compare, window, |view, _, cx| view.stop_comparing(cx)),
            cx.observe_window_activation(window, |view, window, cx| {
                if !window.is_window_active() {
                    view.drag = None;
                    view.stop_comparing(cx);
                    cx.notify();
                }
            }),
            cx.on_release(|view, _| {
                view.restore();
                view.flush();
            }),
        ];
        follow_when(
            &ui.engine.slices().playback,
            cx,
            |old, new| old.dsp != new.dsp || old.output != new.output || old.format != new.format,
            |view, play, _| view.sync(&play),
        );
        follow(&ui.engine.slices().sound, cx, |_, _, _| {});
        Sound {
            ui,
            embedded: route.kind == RouteKind::Settings,
            previous: dsp.clone(),
            output: play.output.as_ref().map(|d| d.key.clone()),
            enabled: dsp.eq.is_some(),
            curve,
            drag: None,
            handles: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            compare,
            original_volume: None,
            gain,
            crossfade,
            untagged,
            untagged_db: dsp.untagged_db,
            balance,
            speed,
            pitch,
            crossfade_ms: dsp.crossfade_ms,
            pan: dsp.balance,
            tempo: dsp.speed,
            semitones: dsp.pitch_semitones,
            pending: None,
            tick: None,
            input,
            form: None,
            search: None,
            _subscriptions: subscriptions,
        }
    })
    .into()
}

fn value(event: &SliderEvent) -> f32 {
    match event {
        SliderEvent::Change(value) | SliderEvent::Release(value) => value.end(),
    }
}

/// The slider moves in octaves, so half speed lies as far from the middle as double speed.
fn tempo(octaves: f32) -> f32 {
    (octaves.exp2() * 20.0).round() / 20.0
}

impl Sound {
    fn sync(&mut self, play: &PlaybackSlice) {
        let dsp = &play.dsp;
        let key = play.output.as_ref().map(|d| d.key.clone());
        let switched = self.output != key;
        if switched {
            // Never send the last movement or restore a comparison on a different device.
            self.output = key;
            self.drag = None;
            self.original_volume = None;
            self.pending = None;
            self.tick = None;
            self.curve = EqCurve::flat();
        }
        if switched
            || (self.previous.eq != dsp.eq
                && self.drag.is_none()
                && self.original_volume.is_none()
                && !matches!(self.pending, Some(PlaybackIntent::SetEq { .. })))
        {
            self.enabled = dsp.eq.is_some();
            if let Some(curve) = &dsp.eq {
                self.curve = curve.clone();
            }
        }
        if switched
            || (self.previous.crossfade_ms != dsp.crossfade_ms
                && !matches!(self.pending, Some(PlaybackIntent::SetCrossfade { .. })))
        {
            self.crossfade_ms = dsp.crossfade_ms;
        }
        if switched
            || (self.previous.untagged_db != dsp.untagged_db
                && !matches!(self.pending, Some(PlaybackIntent::SetUntaggedGain { .. })))
        {
            self.untagged_db = dsp.untagged_db;
        }
        if switched
            || (self.previous.balance != dsp.balance
                && !matches!(self.pending, Some(PlaybackIntent::SetBalance { .. })))
        {
            self.pan = dsp.balance;
        }
        if switched
            || (self.previous.speed != dsp.speed && !matches!(self.pending, Some(PlaybackIntent::SetSpeed { .. })))
        {
            self.tempo = dsp.speed;
        }
        if switched
            || (self.previous.pitch_semitones != dsp.pitch_semitones
                && !matches!(self.pending, Some(PlaybackIntent::SetPitch { .. })))
        {
            self.semitones = dsp.pitch_semitones;
        }
        self.previous = dsp.clone();
    }

    fn rate(&self) -> u32 {
        let play = self.ui.engine.slices().playback.borrow();
        play.output
            .as_ref()
            .and_then(|d| d.sample_rate_hz)
            .or_else(|| play.format.and_then(|f| f.sample_rate_hz))
            .filter(|hz| *hz > 0)
            .unwrap_or(48_000)
    }

    fn play(&self, intent: PlaybackIntent) {
        self.ui.engine.dispatch(Intent::Playback(intent));
    }

    fn edit(&mut self, dragging: bool, cx: &mut Context<Self>) {
        self.enabled = true;
        self.send(
            PlaybackIntent::SetEq {
                curve: Some(self.curve.clone()),
            },
            dragging,
            cx,
        );
    }

    fn flush(&mut self) {
        if let Some(intent) = self.pending.take() {
            self.play(intent);
        }
    }

    // Leading and trailing edges. The timer outlives pointer release so a short flick
    // still sends the final value without exceeding 30 updates per second.
    fn send(&mut self, intent: PlaybackIntent, dragging: bool, cx: &mut Context<Self>) {
        self.restore();
        if self
            .pending
            .as_ref()
            .is_some_and(|old| std::mem::discriminant(old) != std::mem::discriminant(&intent))
        {
            self.flush();
        }
        if dragging {
            self.pending = Some(intent);
            if self.tick.is_none() {
                self.pump(cx);
            }
        } else {
            self.pending = None;
            self.play(intent);
        }
        cx.notify();
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        self.flush();
        self.tick = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_millis(34)).await;
            let _ = view.update(cx, |view, cx| {
                view.tick = None;
                if view.pending.is_some() {
                    view.pump(cx);
                }
            });
        }));
    }

    fn begin_comparing(&mut self, cx: &mut Context<Self>) {
        if !self.enabled || self.original_volume.is_some() {
            return;
        }
        self.flush();
        let volume = self.ui.engine.slices().playback.borrow().dsp.volume;
        self.original_volume = Some(volume);
        // Estimate equal loudness with equal energy per octave. The volume slider
        // is cubic in amplitude, hence the sixth root of the mean power ratio.
        let plot = response_plot(&self.curve, self.rate());
        let power = plot.iter().map(|(_, db)| 10.0_f32.powf(db / 10.0)).sum::<f32>() / plot.len() as f32;
        let value = (volume * power.powf(1.0 / 6.0)).clamp(0.0, 1.0);
        if value < volume {
            self.play(PlaybackIntent::SetVolume { value });
        }
        self.play(PlaybackIntent::SetEq { curve: None });
        if value > volume {
            self.play(PlaybackIntent::SetVolume { value });
        }
        cx.notify();
    }

    fn restore(&mut self) {
        if let Some(value) = self.original_volume.take() {
            self.play(PlaybackIntent::SetEq {
                curve: Some(self.curve.clone()),
            });
            self.play(PlaybackIntent::SetVolume { value });
        }
    }

    fn stop_comparing(&mut self, cx: &mut Context<Self>) {
        if self.original_volume.is_some() {
            self.restore();
            cx.notify();
        }
    }
}

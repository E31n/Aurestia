//! Direct controls must check the current grants again at dispatch. A widget can be
//! suspended or lose a grant while the thumb is down.

use au_contracts::audio::{AmbientLayer, EqCurve};
use au_contracts::engine::{
    EngineApi, Intent, LibraryIntent, PlayTarget, PlaybackIntent, PlaybackSlice, QueueIntent, RepeatMode, SettingKey,
    SettingsIntent, ShuffleMode,
};
use au_contracts::ids::TrackId;
use au_contracts::widget::{Bind, Block, Permission, WidgetState};
use au_ui_kit::controls::{SliderEvent, SliderState, slider, slider_state};
use au_ui_kit::{Playhead, colour, t};
use gpui_kit::{Context, Div, Entity, ParentElement as _, SharedString, Styled as _, Subscription, Window, div};

use super::render::Part;

pub(super) fn granted(engine: &dyn EngineApi, widget: &str, area: &str) -> bool {
    engine.slices().widgets.borrow().installed.iter().any(|info| {
        info.id.0 == widget
            && matches!(info.state, WidgetState::Ready)
            && info
                .grants
                .iter()
                .any(|grant| matches!(grant, Permission::Do { area: name } if name == area))
    })
}

pub(super) fn permitted(engine: &dyn EngineApi, widget: &str, of: &Bind) -> bool {
    let area = match of {
        Bind::Shuffle | Bind::Repeat => "queue",
        Bind::Liked => "library",
        Bind::Eq | Bind::Ambient { .. } | Bind::Crossfade => "sound",
        Bind::Volume | Bind::Position | Bind::Speed | Bind::Pitch | Bind::Muted | Bind::Autoplay => "playback",
        _ => return false,
    };
    granted(engine, widget, area)
}

pub(super) fn label(of: &Bind) -> SharedString {
    match of {
        Bind::Volume => t!("blocks.volume"),
        Bind::Position => t!("blocks.position"),
        Bind::Speed => t!("blocks.speed"),
        Bind::Pitch => t!("blocks.pitch"),
        Bind::Crossfade => t!("blocks.crossfade"),
        Bind::Shuffle => t!("blocks.shuffle"),
        Bind::Repeat => t!("blocks.repeat"),
        Bind::Muted => t!("blocks.muted"),
        Bind::Liked => t!("blocks.liked"),
        Bind::Eq => t!("blocks.eq"),
        Bind::Autoplay => t!("blocks.autoplay"),
        Bind::Ambient { sound } => t!("blocks.ambient", sound = sound.as_str()),
        _ => t!("blocks.action"),
    }
}

pub(super) fn on(engine: &dyn EngineApi, of: &Bind) -> bool {
    let slices = engine.slices();
    let play = slices.playback.borrow();
    match of {
        Bind::Shuffle => slices.queue.borrow().shuffle != ShuffleMode::Off,
        Bind::Repeat => slices.queue.borrow().repeat != RepeatMode::Off,
        Bind::Liked => play.track.as_ref().is_some_and(|t| t.state.liked),
        Bind::Muted => play.dsp.muted || play.dsp.volume <= 0.0,
        Bind::Eq => play.dsp.eq.is_some(),
        Bind::Autoplay => slices.settings.borrow().autoplay(),
        Bind::Ambient { sound } => play.ambient.iter().any(|layer| &layer.sound == sound),
        _ => false,
    }
}

fn ambient(play: &PlaybackSlice, sound: &str, volume: Option<f32>) -> PlaybackIntent {
    let mut layers = play.ambient.clone();
    if let Some(volume) = volume {
        if let Some(layer) = layers.iter_mut().find(|layer| layer.sound == sound) {
            layer.volume = volume;
        } else {
            layers.push(AmbientLayer {
                sound: sound.into(),
                volume,
            });
        }
    } else {
        layers.retain(|layer| layer.sound != sound);
    }
    PlaybackIntent::SetAmbient { layers }
}

pub(super) fn toggle(engine: &dyn EngineApi, widget: &str, of: &Bind) {
    if !permitted(engine, widget, of) {
        return;
    }
    let next = !on(engine, of);
    let slices = engine.slices();
    let play = slices.playback.borrow().clone();
    let intent = match of {
        Bind::Shuffle => Intent::Queue(QueueIntent::SetShuffle {
            mode: if next { ShuffleMode::Tracks } else { ShuffleMode::Off },
        }),
        Bind::Repeat => Intent::Queue(QueueIntent::SetRepeat {
            mode: match slices.queue.borrow().repeat {
                RepeatMode::Off => RepeatMode::All,
                RepeatMode::All => RepeatMode::One,
                _ => RepeatMode::Off,
            },
        }),
        Bind::Liked => {
            let Some(track) = &play.track else { return };
            Intent::Library(LibraryIntent::SetLiked {
                what: PlayTarget::Tracks(vec![track.id]),
                on: next,
            })
        }
        Bind::Muted => Intent::Playback(PlaybackIntent::SetMuted { on: next }),
        Bind::Eq => Intent::Playback(PlaybackIntent::SetEq {
            curve: next.then(|| {
                let sound = slices.sound.borrow();
                sound
                    .eq_profiles
                    .iter()
                    .find(|p| Some(p.id) == sound.active_eq)
                    .map(|p| p.curve.clone())
                    .unwrap_or_else(EqCurve::flat)
            }),
        }),
        Bind::Autoplay => Intent::Settings(SettingsIntent::Set {
            key: SettingKey::PlaybackAutoplay,
            value: next.into(),
        }),
        Bind::Ambient { sound } => Intent::Playback(ambient(&play, sound, next.then_some(0.5))),
        _ => return,
    };
    engine.dispatch(intent);
}

pub(super) fn rate(engine: &dyn EngineApi, widget: &str, track: Option<TrackId>, rating: u8) {
    if !granted(engine, widget, "library") {
        return;
    }
    let Some(id) = track.or_else(|| engine.slices().playback.borrow().track.as_ref().map(|t| t.id)) else {
        return;
    };
    engine.dispatch(Intent::Library(LibraryIntent::SetRating {
        what: PlayTarget::Tracks(vec![id]),
        rating: Some(rating),
    }));
}

/// Playback position updates shouldn't redraw unrelated mixer controls.
pub(super) fn changed(of: &Bind, a: &PlaybackSlice, b: &PlaybackSlice) -> bool {
    match of {
        Bind::Liked => a.track.as_ref().map(|t| t.state.liked) != b.track.as_ref().map(|t| t.state.liked),
        Bind::Muted => (a.dsp.muted || a.dsp.volume <= 0.) != (b.dsp.muted || b.dsp.volume <= 0.),
        Bind::Eq => a.dsp.eq.is_some() != b.dsp.eq.is_some(),
        Bind::Ambient { sound } => {
            let level = |p: &PlaybackSlice| {
                p.ambient
                    .iter()
                    .find(|layer| &layer.sound == sound)
                    .map(|layer| layer.volume)
            };
            level(a) != level(b)
        }
        _ => value(of, a, a.position_ms) != value(of, b, b.position_ms),
    }
}

/// All slider states are normalised. This keeps keyboard steps proportional when duration changes.
fn value(of: &Bind, p: &PlaybackSlice, position: u32) -> f32 {
    match of {
        Bind::Volume => p.dsp.volume,
        Bind::Position => super::live::progress(p, position),
        Bind::Pitch => (p.dsp.pitch_semitones + 12.) / 24.,
        Bind::Speed => (p.dsp.speed - 0.5) / 1.5,
        Bind::Crossfade => p.dsp.crossfade_ms as f32 / 12_000.,
        Bind::Ambient { sound } => p.ambient.iter().find(|l| &l.sound == sound).map_or(0., |l| l.volume),
        _ => 0.,
    }
    .clamp(0., 1.)
}

pub(super) struct Slider {
    state: Entity<SliderState>,
    head: Playhead,
    last_play: Option<(u64, u64, u32)>,
    dragging: bool,
    _events: Subscription,
}

// SliderState::set_value invalidates the slider, even when called from
// inside its own paint. Don't queue another draw for an imperceptible step.
fn position_step(old: f32, target: f32, width: f32, duration_ms: u32) -> bool {
    let delta = target - old;
    delta <= 0. || target >= 1. || delta * width >= 0.5 || delta * duration_ms as f32 >= 100.
}

impl Part {
    fn change(&mut self, event: &SliderEvent, cx: &mut Context<Self>) {
        let Block::Slider { of, .. } = &self.data.node.block else {
            return;
        };
        let Some(slider) = &mut self.slider else { return };
        let engine = self.ui.engine.as_ref();
        if !permitted(engine, &self.data.style.widget, of) {
            slider.dragging = false;
            slider.head = Playhead::default();
            cx.notify();
            return;
        }
        let play = engine.slices().playback.borrow().clone();
        let (v, dragging) = match event {
            SliderEvent::Change(v) => (v.end(), true),
            SliderEvent::Release(v) => (v.end(), false),
        };
        let v = v.clamp(0., 1.);
        slider.dragging = dragging;
        if *of == Bind::Position {
            let ms = (play.duration_ms as f32 * v).round() as u32;
            if dragging {
                slider.head.hold(ms);
            } else {
                slider.head.let_go(ms, engine);
            }
        } else if dragging {
            let intent = match of {
                Bind::Volume => PlaybackIntent::SetVolume { value: v },
                Bind::Speed => PlaybackIntent::SetSpeed { value: 0.5 + v * 1.5 },
                Bind::Pitch => PlaybackIntent::SetPitch {
                    semitones: v * 24. - 12.,
                },
                Bind::Crossfade => PlaybackIntent::SetCrossfade {
                    ms: (v * 12_000.).round() as u32,
                },
                Bind::Ambient { sound } => ambient(&play, sound, Some(v)),
                _ => return,
            };
            engine.dispatch(Intent::Playback(intent));
        }
        cx.notify();
    }

    pub fn slider(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Block::Slider { of, .. } = &self.data.node.block else {
            return div();
        };
        let engine = self.ui.engine.as_ref();
        let allowed = permitted(engine, &self.data.style.widget, of);
        let play = engine.slices().playback.borrow().clone();
        let slider_state = self.slider.get_or_insert_with(|| {
            let state = slider_state(0., 1., 0., cx);
            let events = cx.subscribe(&state, |part, _, event: &SliderEvent, cx| part.change(event, cx));
            Slider {
                state,
                head: Playhead::default(),
                last_play: None,
                dragging: false,
                _events: events,
            }
        });
        let now = slider_state.head.at(&play, engine.mono_ms());
        let target = value(of, &play, now);
        let old = slider_state.state.read(cx).value().end();
        let update = if *of == Bind::Position && play.status == au_contracts::engine::PlayStatus::Playing {
            let key = (play.play, play.seek_sequence, play.duration_ms);
            let width = f32::from(self.data.bounds.get().size.width) * window.scale_factor();
            slider_state.last_play.replace(key) != Some(key) || position_step(old, target, width, play.duration_ms)
        } else {
            slider_state.last_play = None;
            true
        };
        if update && !slider_state.dragging && (old - target).abs() > f32::EPSILON {
            slider_state
                .state
                .update(cx, |state, cx| state.set_value(target, window, cx));
        }
        let label = self
            .data
            .node
            .common
            .label
            .clone()
            .map(SharedString::from)
            .unwrap_or_else(|| label(of));
        // The gauge of the skin, or what the tile has instead of the accent.
        let style = &self.data.style;
        let ink = match colour(style.gauge.fill) {
            fill if fill == style.tokens.accent => colour(style.look.accent),
            // A white gauge is made for dark cards. On a white one it could not be seen.
            fill if fill.l > 0.8 && colour(style.look.ink).l < 0.5 => colour(style.look.accent),
            fill => fill,
        };
        div()
            .w_full()
            // The kit centres a one-rem thumb on both endpoints.
            .px_2()
            .child(slider(&slider_state.state, label).ink(ink).disabled(!allowed))
    }
}

#[test]
fn automatic_progress_skips_tiny_steps_but_keeps_endpoints_and_wraps() {
    assert!(!position_step(0.2, 0.2001, 600., 90_000));
    assert!(position_step(0.2, 0.201, 600., 90_000));
    assert!(position_step(0.2, 0.2002, 600., 600_000));
    assert!(position_step(0.9999, 1., 600., 90_000));
    assert!(position_step(0.201, 0.2, 120., 90_000));
}

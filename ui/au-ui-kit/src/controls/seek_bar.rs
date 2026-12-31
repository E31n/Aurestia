//! The track changes its drawing while the slider keeps its input and accessibility.

use std::cell::Cell;
use std::f32::consts::TAU;
use std::sync::{Arc, LazyLock};

use gpui_kit::base::{LayoutDirection, Slider as BaseSlider, SliderIndicator, SliderTrack};
use gpui_kit::{
    App, Background, Bounds, BoxShadow, ContentMask, Entity, EntityId, FontFeatures, HitboxBehavior, Hsla,
    InteractiveElement as _, IntoElement, LineCap, ParentElement as _, PathBuilder, PathStyle, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement as _, StrokeOptions, Styled as _, Subscription, TestSupportExt as _,
    TextAlign, TextRun, Window, canvas, div, fill, point, px, relative, size,
};

use super::{SliderEvent, SliderState, slider};
use crate::motion::Category;
use crate::theme::{Tokens, font_family};

#[derive(Clone)]
pub enum SeekLook {
    Line,
    Wave,
    Waveform(Arc<[u8]>),
}

impl SeekLook {
    /// A still example for a style picker. Shares the player's drawing without adding a slider or a clock.
    pub fn preview(self) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let width = f32::from(bounds.size.width);
                if width < 12.0 || bounds.is_empty() {
                    return;
                }
                let plot = Plot {
                    bounds,
                    width,
                    rtl: LayoutDirection::global(cx).is_rtl(),
                    colors: *Tokens::get(cx),
                    buffered: &[],
                };
                let played = 0.58;
                match self {
                    Self::Waveform(samples) if !samples.is_empty() => {
                        plot.bars(&samples, played, 1.0, false, window);
                    }
                    Self::Wave => plot.wave(
                        played,
                        Wave {
                            amplitude: 3.0,
                            phase: 0.0,
                        },
                        window,
                    ),
                    _ => {
                        let head = width * played;
                        for (start, length, height, ink) in [
                            (0.0, width, 4.0, plot.colors.ink.opacity(0.25).into()),
                            (0.0, head, 4.0, plot.played_fill()),
                            (head - 5.0, 10.0, 10.0, plot.head_ink().into()),
                        ] {
                            window
                                .paint_quad(fill(plot.rect(start, length, height), ink).corner_radii(px(height / 2.0)));
                        }
                    }
                }
            },
        )
        .w_full()
        .h(px(24.0))
    }
}

/// The loudness of a song as it is drawn. Most songs are nearly equally loud all the way, and their true shape is a
/// plain block. So the range between the quiet and the loud parts of this song fills the bar.
pub fn waveform_shape(samples: &[u8]) -> Arc<[u8]> {
    // The engine saves square roots.
    let power = |s: u8| (f32::from(s) / 255.0).powi(2);
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let at = |percent: usize| sorted.get(sorted.len() * percent / 100).copied().map_or(0.0, power);
    let (quiet, loud) = (at(10), at(98));
    // A song without quiet parts keeps most of its height.
    let floor = (quiet - 0.18 * (loud - quiet)).clamp(0.0, 0.75 * loud);
    if loud <= floor {
        return samples.into();
    }
    samples
        .iter()
        .map(|&s| (255.0 * ((power(s) - floor) / (loud - floor)).clamp(0.0, 1.0)).round() as u8)
        .collect()
}

#[derive(IntoElement)]
pub struct SeekBar {
    state: Entity<SliderState>,
    label: SharedString,
    look: SeekLook,
    buffered: Vec<(f32, f32)>,
    span: Option<(f32, f32)>,
    moving: bool,
    disabled: bool,
    time: Option<Box<dyn Fn(f32) -> SharedString>>,
}

pub fn seek_bar(state: &Entity<SliderState>, label: impl Into<SharedString>) -> SeekBar {
    SeekBar {
        state: state.clone(),
        label: label.into(),
        look: SeekLook::Line,
        buffered: Vec::new(),
        span: None,
        moving: false,
        disabled: false,
        time: None,
    }
}

impl SeekBar {
    pub fn look(mut self, look: SeekLook) -> Self {
        self.look = match look {
            SeekLook::Waveform(samples) if samples.is_empty() => SeekLook::Line,
            other => other,
        };
        self
    }

    pub fn buffered(mut self, parts: impl IntoIterator<Item = (f32, f32)>) -> Self {
        self.buffered = parts.into_iter().collect();
        self
    }

    /// The part on repeat, as shares of the whole song.
    pub fn span(mut self, span: Option<(f32, f32)>) -> Self {
        self.span = span;
        self
    }

    pub fn moving(mut self, moving: bool) -> Self {
        self.moving = moving;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Turns the pointer's share of the song into a time label.
    pub fn time(mut self, format: impl Fn(f32) -> SharedString + 'static) -> Self {
        self.time = Some(Box::new(format));
        self
    }
}

struct Gesture {
    dragging: bool,
    _events: Subscription,
}

impl RenderOnce for SeekBar {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.state.entity_id();
        let view = window.current_view();
        let rtl = LayoutDirection::global(cx).is_rtl();
        let mut root = div()
            .id(("au-seek", id))
            .key_context("Input mode=range")
            .relative()
            .w_full()
            .on_hover(move |_, _, cx| cx.notify(view))
            .on_mouse_move(move |_, _, cx| cx.notify(view));
        if let Some((start, end)) = self.span {
            let (start, end) = (start.clamp(0.0, 1.0), end.clamp(0.0, 1.0));
            if start < end {
                root = root.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(relative(if rtl { 1.0 - end } else { start }))
                        .w(relative(end - start))
                        .rounded(px(6.0))
                        .bg(Tokens::get(cx).accent_fill().opacity(0.14)),
                );
            }
        }

        let disabled = self.disabled;
        let mut active = false;
        if matches!(self.look, SeekLook::Line) {
            let track = slider(&self.state, self.label)
                .buffered(std::mem::take(&mut self.buffered))
                .disabled(disabled);
            root = root.child(track);
        } else {
            let focus = window
                .use_keyed_state(("seek-focus", id), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone();
            let gesture = window.use_keyed_state(("seek-gesture", id), cx, |_, cx| Gesture {
                dragging: false,
                _events: cx.subscribe(&self.state, |gesture: &mut Gesture, _, event: &SliderEvent, cx| {
                    gesture.dragging = matches!(event, SliderEvent::Change(_));
                    cx.notify();
                }),
            });
            let focused = focus.is_focused(window);
            active = focused || gesture.read(cx).dragging;
            let mut base = BaseSlider::new(&self.state)
                .disabled(disabled)
                .accessibility_label(self.label);
            if !disabled || focused {
                base = base.track_focus(&focus.tab_stop(!disabled));
            }
            let (name, height) = if matches!(self.look, SeekLook::Wave) {
                ("au-seek-wave", 24.0)
            } else {
                ("au-seek-waveform", 44.0)
            };
            let track = SliderTrack::new(&self.state)
                .disabled(disabled)
                .w_full()
                .h(px(height))
                .child(SliderIndicator::new(&self.state).size_full());
            let ring = if focused && window.last_input_was_keyboard() {
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(6.0))
                        .border_2()
                        .border_color(Tokens::get(cx).focus),
                )
            } else {
                None
            };
            root = root
                .opacity(if disabled { 0.45 } else { 1.0 })
                .child(div().id(name).test_support().w_full().child(base.w_full().child(track)))
                .children(ring);
        }

        let played = self.state.read(cx).percentage().end.clamp(0.0, 1.0);
        root.child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |bounds, hitbox, window, cx| {
                    let visible = bounds
                        .intersect(&window.content_mask().bounds)
                        .intersect(&window.visual_viewport_bounds());
                    if !window.is_visible() || visible.is_empty() {
                        return;
                    }
                    let hovered = !disabled && hitbox.is_hovered(window);
                    let plot = Plot {
                        bounds,
                        rtl,
                        width: f32::from(bounds.size.width),
                        colors: *Tokens::get(cx),
                        buffered: &self.buffered,
                    };
                    match self.look {
                        SeekLook::Line => {}
                        SeekLook::Wave => {
                            let wave = Wave::next(id, self.moving, window, cx);
                            plot.wave(played, wave, window);
                        }
                        SeekLook::Waveform(samples) => {
                            let growth = growth(id, window, cx);
                            plot.bars(&samples, played, growth, hovered || active, window);
                        }
                    }
                    if hovered && let Some(format) = self.time {
                        let x = window.mouse_position().x;
                        let share = ((x - bounds.left()) / bounds.size.width).clamp(0.0, 1.0);
                        let text = format(if rtl { 1.0 - share } else { share });
                        paint_time(bounds, x, text, &plot.colors, window, cx);
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    }
}

fn growth(id: EntityId, window: &mut Window, cx: &mut App) -> f32 {
    let now = cx.background_executor().now();
    let start = window.use_keyed_state(("seek-arrival", id), cx, |_, _| now);
    let t = (now.saturating_duration_since(*start.read(cx)).as_secs_f32() / 0.3).min(1.0);
    if !Category::Waveform.enabled(cx) || !window.is_visible() || t >= 1.0 {
        return 1.0;
    }
    window.request_animation_frame();
    // Already show the contour on the first paint, even before the next animation frame.
    1.0 - 0.35 * (1.0 - t).powi(3)
}

#[derive(Clone, Copy)]
struct Wave {
    amplitude: f32,
    phase: f32,
}

impl Wave {
    fn next(id: EntityId, moving: bool, window: &mut Window, cx: &mut App) -> Self {
        let now = cx.background_executor().now();
        let target = if moving { 3.0 } else { 0.0 };
        let clock = window.use_keyed_state(("seek-motion", id), cx, |_, _| {
            Cell::new((
                now,
                Self {
                    amplitude: target,
                    phase: 0.0,
                },
                moving,
            ))
        });
        let clock = clock.read(cx);
        let (last, mut wave, was_moving) = clock.get();
        let dt = now.saturating_duration_since(last).as_secs_f32();
        let travel = Category::Waveform.enabled(cx) && window.is_visible();
        if !travel {
            wave.amplitude = target;
        } else {
            if was_moving {
                wave.phase = (wave.phase + dt * TAU * 0.45) % TAU;
            }
            wave.amplitude += (target - wave.amplitude).clamp(-10.0 * dt, 10.0 * dt);
        }
        clock.set((now, wave, moving && travel));
        if travel && (moving || wave.amplitude > 0.0) {
            crate::motion::playback_frame(window, cx);
        }
        wave
    }
}

struct Plot<'a> {
    bounds: Bounds<Pixels>,
    rtl: bool,
    width: f32,
    colors: Tokens,
    buffered: &'a [(f32, f32)],
}

impl Plot<'_> {
    fn x(&self, at: f32) -> Pixels {
        if self.rtl {
            self.bounds.right() - px(at)
        } else {
            self.bounds.left() + px(at)
        }
    }

    fn rect(&self, start: f32, width: f32, height: f32) -> Bounds<Pixels> {
        let left = self.x(if self.rtl { start + width } else { start });
        Bounds {
            origin: point(left, self.bounds.center().y - px(height * 0.5)),
            size: size(px(width), px(height)),
        }
    }

    fn played_fill(&self) -> Background {
        if self.rtl {
            self.colors.reversed_accent_fill()
        } else {
            self.colors.accent_fill()
        }
    }

    fn head_ink(&self) -> Hsla {
        self.colors.accent_at(1.)
    }

    fn bars(&self, samples: &[u8], played: f32, growth: f32, active: bool, window: &mut Window) {
        let count = ((self.width + 2.0) / 5.0) as usize;
        let height_limit = f32::from(self.bounds.size.height).clamp(3.0, 44.0);
        let margin = (self.width + 2.0 - count as f32 * 5.0) * 0.5;
        let head = played * self.width;
        window.paint_layer(|window| {
            for i in 0..count {
                let start = i * samples.len() / count;
                let end = ((i + 1) * samples.len() / count).max(start + 1);
                let part = &samples[start..end];
                let level = part.iter().map(|&s| f32::from(s)).sum::<f32>() / part.len() as f32 / 255.0;
                let height = 3.0 + (height_limit - 3.0) * growth * level;
                let x = margin + 5.0 * i as f32;
                let bar = self.rect(x, 3.0, height);
                let share = (x + 1.5) / self.width;
                let loaded = self.buffered.is_empty() || self.buffered.iter().any(|&(a, b)| a <= share && share <= b);
                let rest = self.colors.ink.opacity(if loaded { 0.25 } else { 0.12 });
                let paint =
                    |window: &mut Window, color: Hsla| window.paint_quad(fill(bar, color).corner_radii(px(1.5)));
                if head >= x + 3.0 {
                    paint(window, self.colors.accent_at((x + 1.5) / head));
                } else if head <= x {
                    paint(window, rest);
                } else {
                    // Clip just the crossing bar so the cut stays square and the ends stay round.
                    let before = self.rect(x, head - x, height);
                    let after = self.rect(head, x + 3.0 - head, height);
                    window.with_content_mask(Some(ContentMask { bounds: before }), |w| paint(w, self.head_ink()));
                    window.with_content_mask(Some(ContentMask { bounds: after }), |w| paint(w, rest));
                }
            }
        });
        if active {
            window.paint_quad(fill(self.rect(head - 1.0, 2.0, 44.0), self.head_ink()).corner_radii(px(1.0)));
        }
    }

    fn wave(&self, played: f32, wave: Wave, window: &mut Window) {
        let head = played * self.width;
        let line = |window: &mut Window, from: f32, to: f32, color: Background| {
            if to > from {
                window.paint_quad(fill(self.rect(from, to - from, 4.0), color).corner_radii(px(2.0)));
            }
        };
        line(window, head, self.width, self.colors.ink.opacity(0.2).into());
        for &(from, to) in self.buffered {
            line(
                window,
                (from * self.width).max(head),
                (to * self.width).min(self.width),
                self.colors.ink_subtle.opacity(0.45).into(),
            );
        }
        if wave.amplitude == 0.0 || head <= 2.0 {
            line(window, 0.0, head, self.played_fill());
        } else {
            let mut path = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
                line_width: 4.0,
                line_cap: LineCap::Round,
                ..Default::default()
            }));
            let at = |x: f32| {
                let fade = ((head - x) / 9.0).clamp(0.0, 1.0);
                let y = wave.amplitude * fade * fade * (3.0 - 2.0 * fade) * (TAU * x / 28.0 + wave.phase).sin();
                point(self.x(x), self.bounds.center().y + px(y))
            };
            path.move_to(at(2.0));
            for x in 3..head.ceil() as usize {
                path.line_to(at(x as f32));
            }
            path.line_to(at(head));
            if let Ok(path) = path.build() {
                window.paint_path(path, self.played_fill());
            }
        }
        window.paint_quad(fill(self.rect(head - 2.0, 4.0, 18.0), self.head_ink()).corner_radii(px(2.0)));
    }
}

// Painted text keeps the pointer hint out of the accessibility tree.
fn paint_time(
    bounds: Bounds<Pixels>,
    x: Pixels,
    text: SharedString,
    tokens: &Tokens,
    window: &mut Window,
    cx: &mut App,
) {
    static TABULAR: LazyLock<FontFeatures> = LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));
    let mut font = gpui_kit::font(font_family());
    font.features = TABULAR.clone();
    let run = TextRun {
        len: text.len(),
        font,
        color: tokens.ink,
        ..TextRun::default()
    };
    let line = window.text_system().shape_line(text, px(12.0), &[run], None);
    let width = (line.width() + px(14.0)).min(bounds.size.width);
    let left = bounds.left() + (x - bounds.left() - width * 0.5).clamp(px(0.0), bounds.size.width - width);
    let label = Bounds {
        origin: point(left, bounds.top() - px(28.0)),
        size: size(width, px(22.0)),
    };
    let shadow = BoxShadow::new(px(0.0), px(2.0), tokens.scrim.opacity(0.35)).blur_radius(px(6.0));
    window.paint_drop_shadows(label, px(6.0).into(), &[shadow]);
    window.paint_quad(fill(label, tokens.surface_raised).corner_radii(px(6.0)));
    window.with_content_mask(Some(ContentMask { bounds: label }), |window| {
        let _ = line.paint(
            label.origin,
            label.size.height,
            TextAlign::Center,
            Some(width),
            window,
            cx,
        );
    });
}

//! Pieces, controls, loading indicators and the customisation menu for the bottom player strip.

use std::f32::consts::TAU;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use au_contracts::audio::OutputDevice;
use au_contracts::engine::{
    Intent, LibraryIntent, PlayTarget, PlaybackIntent, PlaybackSlice, QueueIntent, RepeatMode, ShuffleMode, SleepMode,
};
use au_contracts::nav::RouteKind;
use au_ui_kit::controls::{
    ButtonVariants, Disableable, DropdownMenu, IconSized as _, PopupMenu, PopupMenuItem, SliderState, icon,
    icon_button, icon_toggle, menu_item, slider,
};
use au_ui_kit::motion::{Preset, spring};
use au_ui_kit::{IconName, Registry, Tokens, UiCx, t};
use gpui_kit::base::{Slider as BaseSlider, SliderIndicator, SliderTrack};
use gpui_kit::component::Side;
use gpui_kit::{
    Anchor, Animation, AnimationExt as _, AnyElement, App, Axis, BoxShadow, ClickEvent, Context, Entity,
    FontFeatures, FontWeight, Hsla, InteractiveElement as _, IntoElement, LineCap, ParentElement, PathBuilder,
    PathStyle, Role, ScrollEvent, SharedString, StatefulInteractiveElement as _, StrokeOptions, Styled,
    TestSupportExt as _, WeakEntity, Window, canvas, div, hsla, linear, point, px, relative, text,
};

use super::layout::{BarButton, BarLayout, BarStyle};
use super::state::PlayerBar;
use crate::nav;

pub(super) const SPEEDS: [f32; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
pub(super) const SLEEP_MINUTES: [u32; 4] = [15, 30, 45, 60];
const UNKNOWN_TIME: &str = "–:––";

/// Digits of one width, so that the time does not jiggle.
pub(super) fn tabular() -> FontFeatures {
    static TABULAR: LazyLock<FontFeatures> = LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));
    TABULAR.clone()
}

/// Linear RGBA blend from `from` towards `to`.
pub(super) fn mix(from: Hsla, to: Hsla, share: f32) -> Hsla {
    let (from, to) = (gpui_kit::Rgba::from(from), gpui_kit::Rgba::from(to));
    let between = |a: f32, b: f32| a + (b - a) * share;
    gpui_kit::Rgba {
        r: between(from.r, to.r),
        g: between(from.g, to.g),
        b: between(from.b, to.b),
        a: between(from.a, to.a),
    }
    .into()
}

pub(super) fn floating_shadow(tokens: &Tokens) -> Vec<BoxShadow> {
    let alpha = if tokens.background.l < 0.5 { 0.28 } else { 0.12 };
    vec![BoxShadow {
        color: hsla(0.0, 0.0, 0.0, alpha),
        offset: point(px(0.0), px(8.0)),
        blur_radius: px(24.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

pub(super) fn format_time(ms: u32) -> String {
    let total = u64::from(ms) / 1000;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub(super) fn buffered_spans(slice: &PlaybackSlice) -> Vec<(f32, f32)> {
    if slice.duration_ms == 0 {
        return Vec::new();
    }
    let total = slice.duration_ms as f32;
    slice
        .buffered
        .iter()
        .map(|span| {
            (
                (span.start_ms as f32 / total).clamp(0.0, 1.0),
                (span.end_ms as f32 / total).clamp(0.0, 1.0),
            )
        })
        .filter(|(from, to)| from < to)
        .collect()
}

pub(super) fn slot(id: &'static str, child: impl IntoElement) -> AnyElement {
    div().id(id).test_support().flex().child(child).into_any_element()
}

/// Shared snapshot for rendering the strip's pieces.
pub(super) struct BarView<'a> {
    pub(super) ui: &'a UiCx,
    pub(super) weak: WeakEntity<PlayerBar>,
    pub(super) slice: &'a PlaybackSlice,
    pub(super) tokens: &'a Tokens,
    pub(super) layout: &'a BarLayout,
    pub(super) shuffle: ShuffleMode,
    pub(super) repeat: RepeatMode,
    pub(super) position: u32,
    pub(super) loading: bool,
    pub(super) failed: bool,
    pub(super) playing: bool,
    pub(super) has_track: bool,
    pub(super) reduce_motion: bool,
    pub(super) seek: &'a Entity<SliderState>,
    pub(super) volume: &'a Entity<SliderState>,
    pub(super) seek_hovered: bool,
    pub(super) cover_path: Option<&'a SharedString>,
}

pub(super) fn cover_art(view: &BarView<'_>, size: f32, radius: f32) -> AnyElement {
    let inner: AnyElement = match view.cover_path {
        Some(path) => div()
            .flex_shrink_0()
            .size(px(size))
            .rounded(px(radius))
            .overflow_hidden()
            .child(au_ui_kit::picture(path.clone()).size(px(size)))
            .into_any_element(),
        None => div()
            .flex()
            .flex_shrink_0()
            .size(px(size))
            .items_center()
            .justify_center()
            .rounded(px(radius))
            .bg(view.tokens.surface_raised)
            .border_1()
            .border_color(view.tokens.border)
            .child(icon("music-note").text_color(view.tokens.ink_muted))
            .into_any_element(),
    };
    let open_ui = view.ui.clone();
    div()
        .id("shell-open-player")
        .test_support()
        .flex_shrink_0()
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(t!("shell.page-player"))
        .rounded(px(radius))
        .on_click(move |_: &ClickEvent, _, cx| {
            open_ui.nav.go(nav::route(RouteKind::Player), cx);
        })
        .child(inner)
        .into_any_element()
}

pub(super) fn track_meta(view: &BarView<'_>, single_line: bool, phone: bool, roomy: bool) -> AnyElement {
    let title: SharedString = view
        .slice
        .track
        .as_ref()
        .map(|track| SharedString::from(track.title.clone()))
        .unwrap_or_else(|| t!("shell.nothing-playing"));
    let artist: SharedString = if view.failed {
        t!("bar.failed")
    } else {
        view.slice
            .track
            .as_ref()
            .map(|track| {
                SharedString::from(
                    track
                        .artists
                        .iter()
                        .map(|artist| artist.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                )
            })
            .unwrap_or_default()
    };
    let artist_color = if view.failed {
        view.tokens.danger
    } else {
        view.tokens.ink_muted
    };
    let open_ui = view.ui.clone();
    let mut meta = div()
        .id("shell-open-player-meta")
        .test_support()
        .flex()
        .min_w_0()
        .cursor_pointer()
        .on_click(move |_: &ClickEvent, _, cx| {
            open_ui.nav.go(nav::route(RouteKind::Player), cx);
        });
    if single_line {
        meta = meta.flex_row().items_center().gap(px(6.0)).flex_shrink_1();
        meta = meta.child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text!(title)),
        );
        if !artist.is_empty() {
            meta = meta.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(12.5))
                    .text_color(artist_color)
                    .child("·"),
            );
            meta = meta.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(artist_color)
                    .child(text!(artist)),
            );
        }
    } else {
        meta = meta.flex_col();
        meta = if phone {
            meta.flex_1()
        } else {
            meta.flex_shrink_1().max_w(px(if roomy { 220.0 } else { 150.0 }))
        };
        meta = meta.child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text!(title)),
        );
        if !artist.is_empty() {
            meta = meta.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(artist_color)
                    .child(text!(artist)),
            );
        }
    }
    meta.into_any_element()
}

pub(super) fn like_button(view: &BarView<'_>) -> AnyElement {
    let liked = view.slice.track.as_ref().is_some_and(|track| track.state.liked);
    let engine = view.ui.engine.clone();
    slot(
        "shell-like-slot",
        icon_toggle("shell-like", IconName::Heart, t!("shell.like"), liked).on_click(move |_, _, _| {
            let change = {
                let slice = engine.slices().playback.borrow();
                slice.track.as_ref().map(|track| (track.id, !track.state.liked))
            };
            if let Some((id, on)) = change {
                engine.dispatch(Intent::Library(LibraryIntent::SetLiked {
                    what: PlayTarget::Tracks(vec![id]),
                    on,
                }));
            }
        }),
    )
}

pub(super) fn shuffle_button(view: &BarView<'_>, size: f32) -> AnyElement {
    let on = view.shuffle != ShuffleMode::Off;
    let next = if on { ShuffleMode::Off } else { ShuffleMode::Tracks };
    let engine = view.ui.engine.clone();
    slot(
        "shell-shuffle-slot",
        icon_toggle("shell-shuffle", IconName::Shuffle, t!("bar.shuffle"), on)
            .with_size(px(size))
            .icon_size(px(16.0))
            .on_click(move |_, _, _| {
                engine.dispatch(Intent::Queue(QueueIntent::SetShuffle { mode: next }));
            }),
    )
}

pub(super) fn repeat_button(view: &BarView<'_>, size: f32) -> AnyElement {
    let on = view.repeat != RepeatMode::Off;
    let (icon_name, label, next) = match view.repeat {
        RepeatMode::Off => (IconName::Repeat, t!("bar.repeat"), RepeatMode::All),
        RepeatMode::All => (IconName::Repeat, t!("bar.repeat-all"), RepeatMode::One),
        RepeatMode::One => (IconName::RepeatOne, t!("bar.repeat-one"), RepeatMode::Off),
        _ => (IconName::Repeat, t!("bar.repeat"), RepeatMode::All),
    };
    let engine = view.ui.engine.clone();
    slot(
        "shell-repeat-slot",
        icon_toggle("shell-repeat", icon_name, label, on)
            .with_size(px(size))
            .icon_size(px(16.0))
            .on_click(move |_, _, _| {
                engine.dispatch(Intent::Queue(QueueIntent::SetRepeat { mode: next }));
            }),
    )
}

pub(super) fn previous_button(view: &BarView<'_>, size: f32) -> AnyElement {
    let engine = view.ui.engine.clone();
    slot(
        "shell-previous-slot",
        icon_button("shell-previous", IconName::SkipPrevious, t!("shell.previous"))
            .sized(px(size), px(18.0))
            .disabled(!view.has_track)
            .on_click(move |_, _, _| {
                engine.dispatch(Intent::Playback(PlaybackIntent::Previous));
            }),
    )
}

pub(super) fn next_button(view: &BarView<'_>, size: f32) -> AnyElement {
    let engine = view.ui.engine.clone();
    slot(
        "shell-next-slot",
        icon_button("shell-next", IconName::SkipNext, t!("shell.next"))
            .sized(px(size), px(18.0))
            .disabled(!view.has_track)
            .on_click(move |_, _, _| {
                engine.dispatch(Intent::Playback(PlaybackIntent::Next));
            }),
    )
}

pub(super) fn play_button(view: &BarView<'_>, size: f32, window: &mut Window, cx: &mut App) -> AnyElement {
    let active = view.playing || view.loading;
    let target_radius = if active { 12.0_f32 } else { size * 0.5 };
    let radius = if view.reduce_motion {
        target_radius
    } else {
        spring("shell-play-radius", target_radius, Preset::Smooth, window, cx)
    };
    let (play_icon, play_label) = if view.loading || view.playing {
        (IconName::Pause, t!("shell.pause"))
    } else {
        (IconName::Play, t!("shell.play"))
    };
    let engine = view.ui.engine.clone();
    let failed = view.failed;
    let btn = icon_button("shell-play", play_icon, play_label)
        .primary()
        .sized(px(size), px(18.0))
        .rounded(px(radius))
        .text_color(view.tokens.accent_ink)
        .disabled(!view.has_track)
        .on_click(move |_, _, _| {
            let intent = if failed {
                PlaybackIntent::Play
            } else {
                PlaybackIntent::Toggle
            };
            engine.dispatch(Intent::Playback(intent));
        });
    let inner: AnyElement = if view.loading {
        let color = view.tokens.accent_ink.opacity(0.85);
        let ring: AnyElement = if view.reduce_motion {
            div()
                .absolute()
                .inset_0()
                .child(loading_ring_canvas(0.0, color))
                .into_any_element()
        } else {
            div()
                .absolute()
                .inset_0()
                .with_animation(
                    "shell-play-loading-ring",
                    Animation::new(Duration::from_millis(900))
                        .repeat()
                        .with_easing(linear),
                    move |this, phase| this.child(loading_ring_canvas(phase, color)),
                )
                .into_any_element()
        };
        div()
            .relative()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .child(btn)
            .child(ring)
            .into_any_element()
    } else {
        btn.into_any_element()
    };
    slot("shell-play-slot", inner)
}

fn loading_ring_canvas(phase: f32, color: Hsla) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let center_x = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let center_y = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let radius = (f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5 - 3.0).max(1.0);
            let start_angle = phase * TAU;
            let end_angle = start_angle + TAU * 0.68;
            let start = point(
                px(center_x + radius * start_angle.cos()),
                px(center_y + radius * start_angle.sin()),
            );
            let end = point(
                px(center_x + radius * end_angle.cos()),
                px(center_y + radius * end_angle.sin()),
            );
            let mut builder = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
                line_width: 2.0,
                line_cap: LineCap::Round,
                ..Default::default()
            }));
            builder.move_to(start);
            builder.arc_to(point(px(radius), px(radius)), px(0.0), true, true, end);
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size_full()
    .into_any_element()
}

pub(super) fn elapsed_time(view: &BarView<'_>, width: Option<f32>) -> AnyElement {
    let label = if view.loading && view.slice.duration_ms == 0 {
        SharedString::from(UNKNOWN_TIME)
    } else {
        SharedString::from(format_time(view.position))
    };
    let mut el = div()
        .id("shell-time-elapsed")
        .test_support()
        .flex()
        .flex_shrink_0()
        .justify_end()
        .font_features(tabular())
        .text_size(px(12.0))
        .text_color(view.tokens.ink_muted)
        .child(text!(label));
    if let Some(w) = width {
        el = el.w(px(w));
    }
    el.into_any_element()
}

pub(super) fn right_time(view: &BarView<'_>, width: Option<f32>) -> AnyElement {
    let duration = view.slice.duration_ms;
    let (label, aria) = if duration == 0 {
        if view.loading {
            (SharedString::from(UNKNOWN_TIME), t!("bar.time-duration"))
        } else {
            (SharedString::from(""), t!("bar.time-duration"))
        }
    } else if view.layout.remaining {
        let left = duration.saturating_sub(view.position);
        (SharedString::from(format!("-{}", format_time(left))), t!("bar.time-remaining"))
    } else {
        (SharedString::from(format_time(duration)), t!("bar.time-duration"))
    };
    let mut el = div()
        .id("shell-time-right")
        .test_support()
        .flex()
        .flex_shrink_0()
        .font_features(tabular())
        .text_size(px(12.0))
        .text_color(view.tokens.ink_muted);
    if let Some(w) = width {
        el = el.w(px(w));
    }
    if duration > 0 {
        let weak = view.weak.clone();
        el = el
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(aria)
            .on_click(move |_: &ClickEvent, _, cx| {
                let _ = weak.update(cx, |bar, cx| bar.toggle_remaining(cx));
            });
    }
    if !label.is_empty() {
        el = el.child(text!(label));
    }
    el.into_any_element()
}

pub(super) fn classic_seek(view: &BarView<'_>) -> AnyElement {
    let inner: AnyElement = if view.loading {
        loading_band(6.0, 3.0, view.tokens, view.reduce_motion)
    } else if view.slice.duration_ms == 0 {
        empty_seek_track(6.0, 3.0, view.tokens)
    } else {
        slider(view.seek, t!("shell.seek"))
            .buffered(buffered_spans(view.slice))
            .disabled(!view.has_track)
            .into_any_element()
    };
    div()
        .id("shell-seek-slot")
        .test_support()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .child(inner)
        .into_any_element()
}

pub(super) fn edge_seek(view: &BarView<'_>, base_height: f32) -> AnyElement {
    let height = if view.seek_hovered && !view.loading && view.slice.duration_ms > 0 && view.has_track {
        6.0
    } else {
        base_height
    };
    let bar: AnyElement = if view.loading {
        loading_band(base_height, 0.0, view.tokens, view.reduce_motion)
    } else if view.slice.duration_ms == 0 {
        empty_seek_track(base_height, 0.0, view.tokens)
    } else {
        edge_slider_element(view, height)
    };
    // The corners of a floating strip are round, and a line across them would stick out.
    let inset = px(if view.layout.floating { 16.0 } else { 0.0 });
    let weak = view.weak.clone();
    div()
        .id("shell-seek-slot")
        .test_support()
        .absolute()
        .top_0()
        .left(inset)
        .right(inset)
        .h(px(10.0))
        .cursor_pointer()
        .on_hover(move |hovered, _, cx| {
            let _ = weak.update(cx, |bar, cx| bar.set_seek_hovered(*hovered, cx));
        })
        .child(bar)
        .into_any_element()
}

fn edge_slider_element(view: &BarView<'_>, height: f32) -> AnyElement {
    let track_bg = view.tokens.accent.opacity(0.2);
    let loaded = view.tokens.ink_subtle.opacity(0.45);
    let fill = view.tokens.accent;
    let parts = buffered_spans(view.slice).into_iter().map(move |(from, to)| {
        let (from, to) = (from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(from))
            .w(relative(to - from))
            .bg(loaded)
    });
    BaseSlider::new(view.seek)
        .axis(Axis::Horizontal)
        .disabled(!view.has_track)
        .accessibility_label(t!("shell.seek"))
        .w_full()
        .child(
            SliderTrack::new(view.seek)
                .axis(Axis::Horizontal)
                .disabled(!view.has_track)
                .w_full()
                .h(px(10.0))
                .flex()
                .items_start()
                .child(
                    SliderIndicator::new(view.seek)
                        .relative()
                        .w_full()
                        .h(px(height))
                        .bg(track_bg)
                        .children(parts)
                        .child(edge_fill_bar(view.seek, fill)),
                ),
        )
        .into_any_element()
}

/// Renders the filled portion of an edge slider without a thumb.
#[derive(gpui_kit::IntoElement)]
struct EdgeFillBar {
    state: Entity<SliderState>,
    color: Hsla,
}

impl gpui_kit::RenderOnce for EdgeFillBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let end = self.state.read(cx).percentage().end.clamp(0.0, 1.0);
        div().absolute().top_0().bottom_0().left_0().w(relative(end)).bg(self.color)
    }
}

fn edge_fill_bar(state: &Entity<SliderState>, color: Hsla) -> EdgeFillBar {
    EdgeFillBar {
        state: state.clone(),
        color,
    }
}

fn loading_band(height: f32, radius: f32, tokens: &Tokens, reduce_motion: bool) -> AnyElement {
    let band_color = tokens.accent;
    let track = div()
        .id("shell-seek-loading")
        .test_support()
        .relative()
        .w_full()
        .h(px(height))
        .rounded(px(radius))
        .overflow_hidden()
        .bg(tokens.accent.opacity(0.2))
        .role(Role::Slider)
        .aria_label(t!("shell.seek"));
    if reduce_motion {
        track
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(0.36))
                    .w(relative(0.28))
                    .rounded(px(radius))
                    .bg(band_color),
            )
            .into_any_element()
    } else {
        track
            .with_animation(
                "shell-seek-loading-band",
                Animation::new(Duration::from_millis(1400))
                    .repeat()
                    .with_easing(linear),
                move |this, phase| {
                    this.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(relative(-0.28 + 1.28 * phase))
                            .w(relative(0.28))
                            .rounded(px(radius))
                            .bg(band_color),
                    )
                },
            )
            .into_any_element()
    }
}

fn empty_seek_track(height: f32, radius: f32, tokens: &Tokens) -> AnyElement {
    div()
        .id("shell-seek-empty")
        .w_full()
        .h(px(height))
        .rounded(px(radius))
        .bg(tokens.accent.opacity(0.2))
        .role(Role::Slider)
        .aria_label(t!("shell.seek"))
        .into_any_element()
}

pub(super) fn volume_control(view: &BarView<'_>) -> AnyElement {
    let muted = view.slice.dsp.muted || view.slice.dsp.volume <= 0.0;
    let (icon_name, label) = if muted {
        (IconName::VolumeCross, t!("bar.unmute"))
    } else if view.slice.dsp.volume < 0.45 {
        (IconName::VolumeSmall, t!("bar.mute"))
    } else {
        (IconName::VolumeLoud, t!("bar.mute"))
    };
    let engine = view.ui.engine.clone();
    let next_muted = !view.slice.dsp.muted;
    let mute = icon_button("shell-mute", icon_name, label)
        .sized(px(28.0), px(16.0))
        .text_color(if muted {
            view.tokens.accent
        } else {
            view.tokens.ink_muted
        })
        .on_click(move |_, _, _| {
            engine.dispatch(Intent::Playback(PlaybackIntent::SetMuted { on: next_muted }));
        });
    let slider_slot = slot(
        "shell-volume-slot",
        div().w(px(96.0)).child(slider(view.volume, t!("shell.volume"))),
    );
    let weak = view.weak.clone();
    div()
        .id("shell-volume-group")
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(2.0))
        .on_scroll(move |event: &ScrollEvent, _, cx| {
            let dy = f32::from(event.delta.pixel_delta(px(24.0)).y);
            if dy.abs() > 0.01 {
                let step = if dy > 0.0 { 0.05 } else { -0.05 };
                let _ = weak.update(cx, |bar, cx| bar.adjust_volume_by(step, cx));
            }
        })
        .child(mute)
        .child(slider_slot)
        .into_any_element()
}

pub(super) fn output_button(view: &BarView<'_>) -> AnyElement {
    let outputs = view.slice.outputs.clone();
    let current = view.slice.output.as_ref().map(|device| device.key.clone());
    let engine = view.ui.engine.clone();
    let nav_ui = view.ui.nav.clone();
    slot(
        "shell-output-slot",
        icon_button("shell-output", IconName::Speaker, t!("shell.output"))
            .sized(px(30.0), px(18.0))
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                populate_output_menu(menu, &outputs, current.as_deref(), &engine, &nav_ui)
            }),
    )
}

fn populate_output_menu(
    menu: PopupMenu,
    outputs: &[OutputDevice],
    current: Option<&str>,
    engine: &Arc<dyn au_contracts::engine::EngineApi>,
    nav_ui: &au_ui_kit::Nav,
) -> PopupMenu {
    let system_engine = engine.clone();
    let system_item = menu_item(t!("shell.output-system"), IconName::Monitor, move |_, _| {
        system_engine.dispatch(Intent::Playback(PlaybackIntent::SelectOutput { device: None }));
    })
    .checked(current.is_none());
    let mut menu = menu.check_side(Side::Right).item(system_item);
    for device in outputs {
        let dev_engine = engine.clone();
        let key = device.key.clone();
        let selected = current == Some(device.key.as_str());
        let item = menu_item(device.name.clone(), IconName::Speaker, move |_, _| {
            dev_engine.dispatch(Intent::Playback(PlaybackIntent::SelectOutput {
                device: Some(key.clone()),
            }));
        })
        .checked(selected);
        menu = menu.item(item);
    }
    let sound_nav = nav_ui.clone();
    menu.separator()
        .item(menu_item(t!("shell.output-sound"), IconName::Settings, move |_, cx| {
            sound_nav.go(nav::route(RouteKind::Sound), cx);
        }))
}

pub(super) fn queue_button(view: &BarView<'_>) -> AnyElement {
    let ui = view.ui.clone();
    slot(
        "shell-queue-slot",
        icon_button("shell-queue", IconName::Playlist, t!("shell.queue"))
            .sized(px(30.0), px(18.0))
            .on_click(move |_, _, cx| {
                ui.nav.go(nav::route(RouteKind::Queue), cx);
            }),
    )
}

pub(super) fn lyrics_button(view: &BarView<'_>) -> AnyElement {
    let ui = view.ui.clone();
    slot(
        "shell-lyrics-slot",
        icon_button("shell-lyrics", IconName::ChatSquareQuote, t!("shell.lyrics"))
            .sized(px(30.0), px(18.0))
            .on_click(move |_, _, cx| {
                ui.nav.go(nav::route(RouteKind::Lyrics), cx);
            }),
    )
}

pub(super) fn speed_button(view: &BarView<'_>) -> AnyElement {
    let current = view.slice.dsp.speed;
    let engine = view.ui.engine.clone();
    slot(
        "shell-speed-slot",
        icon_button("shell-speed", IconName::PlaybackSpeed, t!("bar.speed"))
            .sized(px(30.0), px(18.0))
            .text_color(if (current - 1.0).abs() > 0.01 {
                view.tokens.accent
            } else {
                view.tokens.ink_muted
            })
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                populate_speed_menu(menu, current, &engine)
            }),
    )
}

fn populate_speed_menu(
    menu: PopupMenu,
    current: f32,
    engine: &Arc<dyn au_contracts::engine::EngineApi>,
) -> PopupMenu {
    let mut menu = menu.check_side(Side::Right);
    for speed in SPEEDS {
        let speed_engine = engine.clone();
        let label = format!("{speed}×");
        let checked = (current - speed).abs() < 0.01;
        menu = menu.item(
            PopupMenuItem::new(label)
                .checked(checked)
                .on_click(move |_, _, _| {
                    speed_engine.dispatch(Intent::Playback(PlaybackIntent::SetSpeed { value: speed }));
                }),
        );
    }
    menu
}

pub(super) fn sleep_button(view: &BarView<'_>) -> AnyElement {
    let mode = view.slice.sleep.map(|state| state.mode).unwrap_or(SleepMode::Off);
    let active = mode != SleepMode::Off;
    let engine = view.ui.engine.clone();
    slot(
        "shell-sleep-slot",
        icon_button("shell-sleep", IconName::MoonSleep, t!("bar.sleep"))
            .sized(px(30.0), px(18.0))
            .text_color(if active {
                view.tokens.accent
            } else {
                view.tokens.ink_muted
            })
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                populate_sleep_menu(menu, mode, &engine)
            }),
    )
}

fn populate_sleep_menu(
    menu: PopupMenu,
    current: SleepMode,
    engine: &Arc<dyn au_contracts::engine::EngineApi>,
) -> PopupMenu {
    let off_engine = engine.clone();
    let mut menu = menu.check_side(Side::Right).item(
        PopupMenuItem::new(t!("bar.sleep-off"))
            .checked(current == SleepMode::Off)
            .on_click(move |_, _, _| {
                off_engine.dispatch(Intent::Playback(PlaybackIntent::Sleep { mode: SleepMode::Off }));
            }),
    );
    for minutes in SLEEP_MINUTES {
        let timer_engine = engine.clone();
        let checked = current == SleepMode::After { minutes };
        menu = menu.item(
            PopupMenuItem::new(t!("bar.sleep-minutes", minutes = minutes))
                .checked(checked)
                .on_click(move |_, _, _| {
                    timer_engine.dispatch(Intent::Playback(PlaybackIntent::Sleep {
                        mode: SleepMode::After { minutes },
                    }));
                }),
        );
    }
    let end_engine = engine.clone();
    menu.item(
        PopupMenuItem::new(t!("bar.sleep-end-of-song"))
            .checked(current == SleepMode::EndOfTrack)
            .on_click(move |_, _, _| {
                end_engine.dispatch(Intent::Playback(PlaybackIntent::Sleep {
                    mode: SleepMode::EndOfTrack,
                }));
            }),
    )
}

pub(super) fn mini_button(view: &BarView<'_>) -> AnyElement {
    let ui = view.ui.clone();
    slot(
        "shell-mini-slot",
        icon_button("shell-mini", IconName::Pip, t!("bar.mini"))
            .sized(px(30.0), px(18.0))
            .on_click(move |_, _, cx| {
                let _ = Registry::run("mini-player", None, &ui, cx);
            }),
    )
}

#[derive(Clone)]
pub(super) struct MenuSnapshot {
    pub(super) weak: WeakEntity<PlayerBar>,
    pub(super) ui: UiCx,
    pub(super) layout: BarLayout,
    pub(super) overflow: Vec<BarButton>,
    pub(super) outputs: Vec<OutputDevice>,
    pub(super) current_output: Option<String>,
    pub(super) speed: f32,
    pub(super) sleep: SleepMode,
    pub(super) muted: bool,
}

impl MenuSnapshot {
    pub(super) fn from_view(view: &BarView<'_>, overflow: Vec<BarButton>) -> Self {
        Self {
            weak: view.weak.clone(),
            ui: view.ui.clone(),
            layout: view.layout.clone(),
            overflow,
            outputs: view.slice.outputs.clone(),
            current_output: view.slice.output.as_ref().map(|device| device.key.clone()),
            speed: view.slice.dsp.speed,
            sleep: view.slice.sleep.map(|state| state.mode).unwrap_or(SleepMode::Off),
            muted: view.slice.dsp.muted,
        }
    }
}

pub(super) fn more_button(snapshot: MenuSnapshot) -> AnyElement {
    slot(
        "shell-more-slot",
        icon_button("shell-bar-more", IconName::MenuDots, t!("bar.more"))
            .sized(px(30.0), px(18.0))
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, window, cx| {
                build_bar_menu(menu, &snapshot, window, cx)
            }),
    )
}

pub(super) fn build_bar_menu(
    menu: PopupMenu,
    snapshot: &MenuSnapshot,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let mut menu = menu.check_side(Side::Right);

    if !snapshot.overflow.is_empty() {
        for button in &snapshot.overflow {
            menu = add_overflow_item(menu, *button, snapshot, window, cx);
        }
        menu = menu.separator();
    }

    menu = menu.label(t!("bar.style"));
    for style in BarStyle::ALL {
        let weak = snapshot.weak.clone();
        menu = menu.item(
            PopupMenuItem::new(t!(style.label_key()))
                .checked(snapshot.layout.style == style)
                .on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |bar, cx| bar.set_style(style, cx));
                }),
        );
    }

    let weak_floating = snapshot.weak.clone();
    menu = menu.item(
        PopupMenuItem::new(t!("bar.floating"))
            .checked(snapshot.layout.floating)
            .on_click(move |_, _, cx| {
                let _ = weak_floating.update(cx, |bar, cx| bar.toggle_floating(cx));
            }),
    );

    let weak_tint = snapshot.weak.clone();
    menu = menu.item(
        PopupMenuItem::new(t!("bar.tint"))
            .checked(snapshot.layout.tint)
            .on_click(move |_, _, cx| {
                let _ = weak_tint.update(cx, |bar, cx| bar.toggle_tint(cx));
            }),
    );

    menu = menu.separator();
    for button in BarButton::ALL {
        let weak = snapshot.weak.clone();
        menu = menu.item(
            PopupMenuItem::new(t!(button.label_key()))
                .checked(snapshot.layout.shows(button))
                .on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |bar, cx| bar.toggle_button(button, cx));
                }),
        );
    }

    let weak_reset = snapshot.weak.clone();
    menu.separator().item(
        PopupMenuItem::new(t!("bar.reset")).on_click(move |_, _, cx| {
            let _ = weak_reset.update(cx, |bar, cx| bar.reset_layout(cx));
        }),
    )
}

fn add_overflow_item(
    menu: PopupMenu,
    button: BarButton,
    snapshot: &MenuSnapshot,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    match button {
        BarButton::Volume => {
            let engine = snapshot.ui.engine.clone();
            let next_muted = !snapshot.muted;
            let (label, icon) = if snapshot.muted {
                (t!("bar.unmute"), IconName::VolumeLoud)
            } else {
                (t!("bar.mute"), IconName::VolumeCross)
            };
            menu.item(menu_item(label, icon, move |_, _| {
                engine.dispatch(Intent::Playback(PlaybackIntent::SetMuted { on: next_muted }));
            }))
        }
        BarButton::Output => {
            let outputs = snapshot.outputs.clone();
            let current = snapshot.current_output.clone();
            let engine = snapshot.ui.engine.clone();
            let nav_ui = snapshot.ui.nav.clone();
            menu.submenu_with_icon(
                Some(gpui_kit::component::Icon::new(IconName::Speaker)),
                t!("shell.output"),
                window,
                cx,
                move |sub, _, _| populate_output_menu(sub, &outputs, current.as_deref(), &engine, &nav_ui),
            )
        }
        BarButton::Queue => {
            let ui = snapshot.ui.clone();
            menu.item(menu_item(t!("shell.queue"), IconName::Playlist, move |_, cx| {
                ui.nav.go(nav::route(RouteKind::Queue), cx);
            }))
        }
        BarButton::Lyrics => {
            let ui = snapshot.ui.clone();
            menu.item(menu_item(t!("shell.lyrics"), IconName::ChatSquareQuote, move |_, cx| {
                ui.nav.go(nav::route(RouteKind::Lyrics), cx);
            }))
        }
        BarButton::Speed => {
            let speed = snapshot.speed;
            let engine = snapshot.ui.engine.clone();
            menu.submenu_with_icon(
                Some(gpui_kit::component::Icon::new(IconName::PlaybackSpeed)),
                t!("bar.speed"),
                window,
                cx,
                move |sub, _, _| populate_speed_menu(sub, speed, &engine),
            )
        }
        BarButton::Sleep => {
            let sleep = snapshot.sleep;
            let engine = snapshot.ui.engine.clone();
            menu.submenu_with_icon(
                Some(gpui_kit::component::Icon::new(IconName::MoonSleep)),
                t!("bar.sleep"),
                window,
                cx,
                move |sub, _, _| populate_sleep_menu(sub, sleep, &engine),
            )
        }
        BarButton::Mini => {
            let ui = snapshot.ui.clone();
            menu.item(menu_item(t!("bar.mini"), IconName::Pip, move |_, cx| {
                let _ = Registry::run("mini-player", None, &ui, cx);
            }))
        }
        _ => menu,
    }
}

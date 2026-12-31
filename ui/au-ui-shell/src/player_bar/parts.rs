//! Pieces, controls, loading indicators and the customisation menu for the bottom player strip.

use std::sync::{Arc, LazyLock};

use au_contracts::engine::{
    Intent, PlayStatus, PlaybackIntent, PlaybackSlice, QueueIntent, RepeatMode, ShuffleMode, SleepMode,
};
use au_contracts::nav::RouteKind;
use au_ui_kit::controls::{
    ButtonVariants, Disableable, DropdownMenu, IconSized as _, PopupMenu, SliderState, icon_button, icon_toggle,
    menu_choice, menu_item, moving_icon, popup_menu, slider,
};
use au_ui_kit::loading::{buffering_button, loading_button, loading_line};
use au_ui_kit::motion::{Category, Preset, spring_with_travel};
use au_ui_kit::{IconName, Registry, Tokens, UiCx, t, type_size};
use gpui_kit::base::{Slider as BaseSlider, SliderIndicator, SliderTrack};
use gpui_kit::component::Side;
use gpui_kit::{
    Anchor, AnyElement, App, Axis, ClickEvent, Context, Entity, FontFeatures, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement, Role, ScrollEvent, SharedString, StatefulInteractiveElement as _, Styled,
    TestSupportExt as _, WeakEntity, Window, div, px, relative, text,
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

pub(crate) fn format_time(ms: u32) -> String {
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
    pub(super) time_width: f32,
    pub(super) show_like: bool,
    pub(super) position: u32,
    pub(super) loading: bool,
    pub(super) failed: bool,
    pub(super) playing: bool,
    pub(super) has_track: bool,
    pub(super) reduce_motion: bool,
    pub(super) static_loading: bool,
    pub(super) song_left: f32,
    pub(super) seek: &'a Entity<SliderState>,
    pub(super) volume: &'a Entity<SliderState>,
    pub(super) seek_hovered: bool,
    pub(super) edge_focus: &'a gpui_kit::FocusHandle,
    pub(super) page: RouteKind,
}

pub(super) fn cover_art(view: &BarView<'_>, size: f32, radius: f32) -> AnyElement {
    // Let the artwork grow inside its button. Neighbouring controls and the
    // target under the pointer keep their final geometry throughout.
    let side = size * (1.0 - 0.14 * view.song_left);
    let inner =
        au_ui_kit::cover::cover(view.slice.track.as_ref().and_then(|track| track.cover), px(side)).round(px(radius));
    let open_ui = view.ui.clone();
    div()
        .id("shell-open-player")
        .tab_index(0)
        .focus_visible(|style| {
            style.shadow(vec![
                gpui_kit::BoxShadow::new(px(0.), px(0.), view.tokens.focus).spread_radius(px(2.)),
            ])
        })
        .test_support()
        .flex()
        .items_center()
        .justify_center()
        .size(px(size))
        .flex_shrink_0()
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(t!("shell.page-player"))
        .rounded(px(radius))
        .on_click(move |event, _, cx| {
            // Keep the artwork as the keyboard stop without firing the parent click twice.
            if matches!(event, ClickEvent::Keyboard(_)) {
                cx.stop_propagation();
                open_ui.nav.go(nav::route(RouteKind::Player), cx);
            }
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
    let mut meta = div()
        .id("shell-open-player-meta")
        .test_support()
        .relative()
        .top(px(5.0 * view.song_left))
        .opacity(1.0 - 0.7 * view.song_left * view.song_left)
        .flex()
        .min_w_0();
    if single_line {
        meta = meta.flex_row().items_center().gap(px(6.0)).flex_shrink_1();
        meta = meta.child(
            div()
                .min_w_0()
                .truncate()
                .text_size(type_size(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text!(title)),
        );
        if !artist.is_empty() {
            meta = meta.child(
                div()
                    .flex_shrink_0()
                    .text_size(type_size(12.5))
                    .text_color(artist_color)
                    .child("·"),
            );
            meta = meta.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(type_size(12.5))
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
                .text_size(type_size(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text!(title)),
        );
        if !artist.is_empty() {
            meta = meta.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(type_size(12.5))
                    .text_color(artist_color)
                    .child(text!(artist)),
            );
        }
    }
    meta.into_any_element()
}

pub(super) fn like_button(view: &BarView<'_>) -> AnyElement {
    let liked = view.slice.track.as_ref().is_some_and(|track| track.state.liked);
    let ui = view.ui.clone();
    let label = t!("bar.like");
    let button = gpui_kit::component::button::Button::new("shell-like")
        .key_context("AuButton")
        .ghost()
        .icon(au_ui_kit::track_list::like_icon(liked))
        .accessibility_label(label.clone())
        .tooltip(label)
        .toggled(liked)
        .text_color(if liked {
            view.tokens.accent
        } else {
            view.tokens.ink_muted
        })
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            super::commands::toggle_like(&ui);
        });
    slot(
        "shell-like-slot",
        transport_icon("like-motion", button, 32., view.has_track),
    )
}

fn next_shuffle(mode: ShuffleMode) -> ShuffleMode {
    if mode == ShuffleMode::Off {
        ShuffleMode::Tracks
    } else {
        ShuffleMode::Off
    }
}

pub(super) fn shuffle_button(view: &BarView<'_>, size: f32) -> AnyElement {
    let on = view.shuffle != ShuffleMode::Off;
    let next = next_shuffle(view.shuffle);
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

fn repeat_state(mode: RepeatMode) -> (IconName, SharedString, RepeatMode) {
    match mode {
        RepeatMode::All => (IconName::Repeat, t!("bar.repeat-all"), RepeatMode::One),
        RepeatMode::One => (IconName::RepeatOne, t!("bar.repeat-one"), RepeatMode::Off),
        _ => (IconName::RepeatOff, t!("bar.repeat"), RepeatMode::All),
    }
}

pub(super) fn repeat_button(view: &BarView<'_>, size: f32) -> AnyElement {
    let on = view.repeat != RepeatMode::Off;
    let (icon_name, label, next) = repeat_state(view.repeat);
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

fn transport_icon(
    id: &'static str,
    button: gpui_kit::component::button::Button,
    size: f32,
    enabled: bool,
) -> AnyElement {
    if enabled {
        moving_icon(id, button, px(size), px(18.0)).into_any_element()
    } else {
        button.sized(px(size), px(18.0)).disabled(true).into_any_element()
    }
}

pub(super) fn previous_button(view: &BarView<'_>, size: f32) -> AnyElement {
    let engine = view.ui.engine.clone();
    let button = icon_button("shell-previous", IconName::SkipPrevious, t!("shell.previous"))
        .on_click(move |_, _, _| engine.dispatch(Intent::Playback(PlaybackIntent::Previous)));
    slot(
        "shell-previous-slot",
        transport_icon("previous-motion", button, size, view.has_track),
    )
}

pub(super) fn next_button(view: &BarView<'_>, size: f32) -> AnyElement {
    let engine = view.ui.engine.clone();
    let button = icon_button("shell-next", IconName::SkipNext, t!("shell.next"))
        .on_click(move |_, _, _| engine.dispatch(Intent::Playback(PlaybackIntent::Next)));
    slot(
        "shell-next-slot",
        transport_icon("next-motion", button, size, view.has_track),
    )
}

pub(super) fn play_button(view: &BarView<'_>, size: f32, window: &mut Window, cx: &mut App) -> AnyElement {
    let active = view.playing || view.loading;
    let target_radius = if active { 12.0_f32 } else { size * 0.5 };
    let radius = spring_with_travel(
        "shell-play-radius",
        target_radius,
        Preset::Smooth,
        !view.reduce_motion,
        window,
        cx,
    );
    if view.slice.status == PlayStatus::Loading {
        let label = t!("shell.loading-song");
        let button = loading_button("shell-play", label, size, radius, view.tokens, view.static_loading);
        return slot("shell-play-slot", button);
    }
    let (play_icon, play_label) = if view.loading || view.playing {
        (IconName::Pause, t!("shell.pause"))
    } else {
        (IconName::Play, t!("shell.play"))
    };
    let engine = view.ui.engine.clone();
    let failed = view.failed;
    let btn = icon_button("shell-play", play_icon, play_label)
        .primary()
        .rounded(px(radius))
        .text_color(view.tokens.accent_ink)
        .on_click(move |_, _, _| {
            let intent = if failed {
                PlaybackIntent::Play
            } else {
                PlaybackIntent::Toggle
            };
            engine.dispatch(Intent::Playback(intent));
        });
    let slices = view.ui.engine.slices();
    let can_start = view.has_track
        || slices.queue.borrow().count > 0
        || (slices.settings.borrow().autoplay() && slices.library.borrow().tracks > 0);
    let btn = transport_icon("play-motion", btn, size, can_start);
    let inner: AnyElement = if view.loading {
        buffering_button(
            "shell-play-ring",
            btn,
            size,
            view.tokens.accent_ink,
            view.static_loading,
        )
    } else {
        btn
    };
    slot("shell-play-slot", inner)
}

pub(super) fn elapsed_time(view: &BarView<'_>) -> AnyElement {
    let label = match view.slice.download_percent {
        Some(percent) => SharedString::from(format!("{percent}%")),
        None => SharedString::from(format_time(view.position)),
    };
    div()
        .id("shell-time-elapsed")
        .w(px(view.time_width))
        .test_support()
        .flex()
        .flex_shrink_0()
        .justify_end()
        .font_features(tabular())
        .text_size(type_size(12.0))
        .text_color(view.tokens.ink_muted)
        .child(text!(label))
        .into_any_element()
}

pub(super) fn right_time(view: &BarView<'_>) -> AnyElement {
    let duration = view.slice.duration_ms;
    let (label, aria) = if duration == 0 {
        (SharedString::from(UNKNOWN_TIME), t!("bar.time-duration"))
    } else if view.layout.remaining {
        let left = duration.saturating_sub(view.position);
        (
            SharedString::from(format!("-{}", format_time(left))),
            t!("bar.time-remaining"),
        )
    } else {
        (SharedString::from(format_time(duration)), t!("bar.time-duration"))
    };
    let mut el = div()
        .id("shell-time-right")
        .w(px(view.time_width))
        .test_support()
        .flex()
        .flex_shrink_0()
        .font_features(tabular())
        .text_size(type_size(12.0))
        .text_color(view.tokens.ink_muted);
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
    el.child(text!(label)).into_any_element()
}

pub(super) fn classic_seek(view: &BarView<'_>) -> AnyElement {
    let inner: AnyElement = if let Some(percent) = view.slice.download_percent {
        au_ui_kit::loading::download_line(
            "shell-seek-download",
            t!("shell.loading-song"),
            percent,
            6.0,
            view.tokens,
        )
    } else if view.loading {
        loading_band(6.0, 3.0, view.tokens, view.static_loading)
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
        .key_context("Input mode=range")
        .test_support()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .child(inner)
        .into_any_element()
}

pub(super) fn edge_seek(view: &BarView<'_>, base_height: f32, window: &mut Window, cx: &mut App) -> AnyElement {
    let interactive =
        view.slice.download_percent.is_none() && !view.loading && view.slice.duration_ms > 0 && view.has_track;
    let height = spring_with_travel(
        "edge-seek-height",
        if view.seek_hovered && interactive {
            6.0
        } else {
            base_height
        },
        Preset::Snappy,
        interactive && Category::Hover.enabled(cx),
        window,
        cx,
    );
    let bar: AnyElement = if let Some(percent) = view.slice.download_percent {
        au_ui_kit::loading::download_line(
            "shell-seek-download",
            t!("shell.loading-song"),
            percent,
            base_height,
            view.tokens,
        )
    } else if view.loading {
        loading_band(base_height, 0.0, view.tokens, view.static_loading)
    } else if view.slice.duration_ms == 0 {
        empty_seek_track(base_height, 0.0, view.tokens)
    } else {
        edge_slider_element(view, height)
    };
    let slot = div()
        .id("shell-seek-slot")
        .key_context("Input mode=range")
        .test_support()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(10.0))
        .child(bar);
    if !interactive {
        return slot.into_any_element();
    }
    let weak = view.weak.clone();
    slot.cursor_pointer()
        .on_hover(move |hovered, _, cx| {
            let _ = weak.update(cx, |bar, cx| bar.set_seek_hovered(*hovered, cx));
        })
        .into_any_element()
}

fn edge_slider_element(view: &BarView<'_>, height: f32) -> AnyElement {
    let track_bg = view.tokens.accent_fill().opacity(0.2);
    let loaded = view.tokens.ink_subtle.opacity(0.45);
    let fill = view.tokens.accent_fill();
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
    let base = BaseSlider::new(view.seek);
    let base = if view.has_track {
        base.track_focus(view.edge_focus)
    } else {
        base
    };
    base.axis(Axis::Horizontal)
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
    color: gpui_kit::Background,
}

impl gpui_kit::RenderOnce for EdgeFillBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let end = self.state.read(cx).percentage().end.clamp(0.0, 1.0);
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w(relative(end))
            .bg(self.color)
    }
}

fn edge_fill_bar(state: &Entity<SliderState>, color: gpui_kit::Background) -> EdgeFillBar {
    EdgeFillBar {
        state: state.clone(),
        color,
    }
}

fn loading_band(height: f32, radius: f32, tokens: &Tokens, reduce_motion: bool) -> AnyElement {
    loading_line(
        "shell-seek-loading",
        t!("shell.seek"),
        height,
        radius,
        tokens,
        reduce_motion,
    )
}

fn empty_seek_track(height: f32, radius: f32, tokens: &Tokens) -> AnyElement {
    div()
        .id("shell-seek-empty")
        .test_support()
        .flex()
        .items_center()
        .w_full()
        .h(px(height))
        .rounded(px(radius))
        .bg(tokens.ink_muted.opacity(0.25))
        .child(div().size(px(height + 2.0)).rounded_full().bg(tokens.ink_muted))
        .role(Role::ProgressIndicator)
        .aria_label(t!("shell.seek"))
        .into_any_element()
}

pub(super) fn volume_control(view: &BarView<'_>) -> AnyElement {
    use super::layout::{VOLUME_GAP, VOLUME_MUTE, VOLUME_TRACK};
    let muted = view.slice.dsp.muted || view.slice.dsp.volume <= 0.0;
    let (icon_name, label) = if muted {
        (IconName::VolumeCross, t!("bar.unmute"))
    } else if view.slice.dsp.volume < 0.45 {
        (IconName::VolumeSmall, t!("bar.mute"))
    } else {
        (IconName::VolumeLoud, t!("bar.mute"))
    };
    let engine = view.ui.engine.clone();
    let next_muted = !muted;
    let mute = icon_button("shell-mute", icon_name, label)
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
        div()
            .w(px(VOLUME_TRACK))
            .child(slider(view.volume, t!("bar.volume")).dimmed(view.slice.dsp.muted)),
    );
    let weak = view.weak.clone();
    div()
        .id("shell-volume-group")
        .key_context("Input mode=range")
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(VOLUME_GAP))
        .pr(px(VOLUME_GAP))
        .on_scroll(move |event: &ScrollEvent, _, cx| {
            let dy = f32::from(event.delta.pixel_delta(px(24.0)).y);
            if dy.abs() > 0.01 {
                let step = if dy > 0.0 { 0.05 } else { -0.05 };
                let _ = weak.update(cx, |bar, cx| bar.adjust_volume_by(step, cx));
            }
        })
        .child(moving_icon("mute-motion", mute, px(VOLUME_MUTE), px(16.0)))
        .child(slider_slot)
        .into_any_element()
}

pub(super) fn output_button(view: &BarView<'_>) -> AnyElement {
    let ui = view.ui.clone();
    slot(
        "shell-output-slot",
        icon_button("shell-output", IconName::Speaker, t!("bar.output"))
            .sized(px(super::layout::EXTRA_BUTTON), px(18.0))
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, window, _| {
                populate_output_menu(popup_menu(menu, window), &ui)
            }),
    )
}

// Read devices only when the menu opens. A position tick should not copy their names.
fn populate_output_menu(menu: PopupMenu, ui: &UiCx) -> PopupMenu {
    let slice = ui.engine.slices().playback.borrow().clone();
    let current = slice.output.as_ref().map(|device| device.key.as_str());
    let system_engine = ui.engine.clone();
    let system_item = menu_item(t!("shell.output-system"), IconName::Monitor, move |_, _| {
        system_engine.dispatch(Intent::Playback(PlaybackIntent::SelectOutput { device: None }));
    })
    .checked(current.is_none());
    let mut menu = menu.check_side(Side::Left).item(system_item);
    for device in &slice.outputs {
        let dev_engine = ui.engine.clone();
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
    let sound_nav = ui.nav.clone();
    let ambient_nav = ui.nav.clone();
    menu.separator()
        .item(menu_item(t!("shell.output-sound"), IconName::Settings, move |_, cx| {
            sound_nav.go(nav::route(RouteKind::Sound), cx);
        }))
        .item(menu_item(t!("bar.ambient"), IconName::CloudRain, move |_, cx| {
            ambient_nav.go(nav::route(RouteKind::Ambient), cx);
        }))
}

pub(super) struct PageAction {
    kind: RouteKind,
    icon: IconName,
    id: &'static str,
    slot: &'static str,
}

impl PageAction {
    pub(super) const QUEUE: Self = Self {
        kind: RouteKind::Queue,
        icon: IconName::Playlist,
        id: "shell-queue",
        slot: "shell-queue-slot",
    };
    pub(super) const LYRICS: Self = Self {
        kind: RouteKind::Lyrics,
        icon: IconName::ChatSquareQuote,
        id: "shell-lyrics",
        slot: "shell-lyrics-slot",
    };
    pub(super) const VISUALIZER: Self = Self {
        kind: RouteKind::Visualizer,
        icon: IconName::Soundwave,
        id: "shell-visualizer",
        slot: "shell-visualizer-slot",
    };

    pub(super) fn button(self, view: &BarView<'_>) -> AnyElement {
        let ui = view.ui.clone();
        slot(
            self.slot,
            icon_toggle(self.id, self.icon, nav::title(self.kind), view.page == self.kind)
                .with_size(px(super::layout::EXTRA_BUTTON))
                .on_click(move |_, _, cx| nav::toggle(&ui, self.kind, cx)),
        )
    }

    fn overflow(self, menu: PopupMenu, ui: &UiCx, cx: &App) -> PopupMenu {
        let active = ui.nav.current(cx).kind == self.kind;
        let ui = ui.clone();
        menu.item(
            menu_item(nav::title(self.kind), self.icon, move |_, cx| {
                nav::toggle(&ui, self.kind, cx)
            })
            .checked(active),
        )
    }
}

pub(super) fn speed_button(view: &BarView<'_>) -> AnyElement {
    let current = view.slice.dsp.speed;
    let engine = view.ui.engine.clone();
    slot(
        "shell-speed-slot",
        icon_button("shell-speed", IconName::PlaybackSpeed, t!("bar.speed"))
            .sized(px(super::layout::EXTRA_BUTTON), px(18.0))
            .text_color(if (current - 1.0).abs() > 0.01 {
                view.tokens.accent
            } else {
                view.tokens.ink_muted
            })
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, window, _| {
                let menu = popup_menu(menu, window);
                populate_speed_menu(menu, current, &engine)
            }),
    )
}

fn populate_speed_menu(menu: PopupMenu, current: f32, engine: &Arc<dyn au_contracts::engine::EngineApi>) -> PopupMenu {
    let mut menu = menu.check_side(Side::Left);
    for speed in SPEEDS {
        let speed_engine = engine.clone();
        let label = format!("{speed}×");
        let checked = (current - speed).abs() < 0.01;
        menu = menu.item(menu_choice(label).checked(checked).on_click(move |_, _, _| {
            speed_engine.dispatch(Intent::Playback(PlaybackIntent::SetSpeed { value: speed }));
        }));
    }
    menu
}

pub(super) fn sleep_button(view: &BarView<'_>) -> AnyElement {
    let mode = view.slice.sleep.map(|state| state.mode).unwrap_or(SleepMode::Off);
    let active = mode != SleepMode::Off;
    let engine = view.ui.engine.clone();
    let nav_ui = view.ui.nav.clone();
    slot(
        "shell-sleep-slot",
        icon_button("shell-sleep", IconName::MoonSleep, t!("bar.sleep"))
            .sized(px(super::layout::EXTRA_BUTTON), px(18.0))
            .text_color(if active {
                view.tokens.accent
            } else {
                view.tokens.ink_muted
            })
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, window, _| {
                let menu = popup_menu(menu, window);
                populate_sleep_menu(menu, mode, &engine, &nav_ui)
            }),
    )
}

fn populate_sleep_menu(
    menu: PopupMenu,
    current: SleepMode,
    engine: &Arc<dyn au_contracts::engine::EngineApi>,
    nav_ui: &au_ui_kit::Nav,
) -> PopupMenu {
    let off_engine = engine.clone();
    let mut menu = menu.check_side(Side::Left);
    // The menu is made when it opens, so the time is right.
    let ends = engine.slices().playback.borrow().sleep.and_then(|s| s.ends_at_mono_ms);
    if let Some(left) = ends.and_then(|at| at.checked_sub(engine.mono_ms())) {
        // Not a heading: those are never read out.
        let left = t!("bar.sleep-left", minutes = left.div_ceil(60_000).max(1));
        menu = menu.item(menu_choice(left).disabled(true));
    }
    menu = menu.item(
        menu_choice(t!("bar.sleep-off"))
            .checked(current == SleepMode::Off)
            .on_click(move |_, _, _| {
                off_engine.dispatch(Intent::Playback(PlaybackIntent::Sleep { mode: SleepMode::Off }));
            }),
    );
    for minutes in SLEEP_MINUTES {
        let timer_engine = engine.clone();
        let checked = current == SleepMode::After { minutes };
        menu = menu.item(
            menu_choice(t!("bar.sleep-minutes", minutes = minutes))
                .checked(checked)
                .on_click(move |_, _, _| {
                    timer_engine.dispatch(Intent::Playback(PlaybackIntent::Sleep {
                        mode: SleepMode::After { minutes },
                    }));
                }),
        );
    }
    for (mode, label) in [
        (SleepMode::EndOfTrack, t!("bar.sleep-end-of-song")),
        (SleepMode::EndOfQueue, t!("bar.sleep-end-of-queue")),
    ] {
        let engine = engine.clone();
        menu = menu.item(menu_choice(label).checked(current == mode).on_click(move |_, _, _| {
            engine.dispatch(Intent::Playback(PlaybackIntent::Sleep { mode }));
        }));
    }
    // What people fall asleep to is next to when it ends.
    let nav_ui = nav_ui.clone();
    menu.separator()
        .item(menu_item(t!("bar.ambient"), IconName::CloudRain, move |_, cx| {
            nav_ui.go(nav::route(RouteKind::Ambient), cx);
        }))
}

pub(super) fn mini_button(view: &BarView<'_>) -> AnyElement {
    let ui = view.ui.clone();
    slot(
        "shell-mini-slot",
        icon_button("shell-mini", IconName::Pip, t!("bar.mini"))
            .sized(px(super::layout::EXTRA_BUTTON), px(18.0))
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
    pub(super) speed: f32,
    pub(super) sleep: SleepMode,
    pub(super) muted: bool,
    shuffle: ShuffleMode,
    repeat: RepeatMode,
    liked: Option<bool>,
}

impl MenuSnapshot {
    pub(super) fn from_view(view: &BarView<'_>, overflow: Vec<BarButton>) -> Self {
        Self {
            weak: view.weak.clone(),
            ui: view.ui.clone(),
            layout: view.layout.clone(),
            overflow,
            speed: view.slice.dsp.speed,
            shuffle: view.shuffle,
            repeat: view.repeat,
            liked: view.slice.track.as_ref().map(|track| track.state.liked),
            sleep: view.slice.sleep.map(|state| state.mode).unwrap_or(SleepMode::Off),
            muted: view.slice.dsp.muted || view.slice.dsp.volume <= 0.0,
        }
    }
}

pub(super) fn more_button(snapshot: MenuSnapshot) -> AnyElement {
    slot(
        "shell-more-slot",
        icon_button("shell-bar-more", IconName::MenuDots, t!("bar.more"))
            .sized(px(super::layout::EXTRA_BUTTON), px(18.0))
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
    let mut menu = popup_menu(menu, window).check_side(Side::Left);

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
            menu_choice(t!(style.label_key()))
                .checked(snapshot.layout.style == style)
                .on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |bar, cx| bar.set_style(style, cx));
                }),
        );
    }

    menu = menu.separator();
    for button in BarButton::ALL {
        let weak = snapshot.weak.clone();
        menu = menu.item(
            menu_choice(t!(button.label_key()))
                .checked(snapshot.layout.shows(button))
                .on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |bar, cx| bar.toggle_button(button, cx));
                }),
        );
    }

    let weak_reset = snapshot.weak.clone();
    menu.separator()
        .item(menu_choice(t!("bar.reset")).on_click(move |_, _, cx| {
            let _ = weak_reset.update(cx, |bar, cx| bar.reset_layout(cx));
        }))
}

fn add_overflow_item(
    menu: PopupMenu,
    button: BarButton,
    snapshot: &MenuSnapshot,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    match button {
        BarButton::Shuffle => {
            let engine = snapshot.ui.engine.clone();
            let mode = next_shuffle(snapshot.shuffle);
            menu.item(
                menu_item(t!("bar.shuffle"), IconName::Shuffle, move |_, _| {
                    engine.dispatch(Intent::Queue(QueueIntent::SetShuffle { mode }));
                })
                .checked(snapshot.shuffle != ShuffleMode::Off),
            )
        }
        BarButton::Repeat => {
            let engine = snapshot.ui.engine.clone();
            let (icon, label, mode) = repeat_state(snapshot.repeat);
            menu.item(
                menu_item(label, icon, move |_, _| {
                    engine.dispatch(Intent::Queue(QueueIntent::SetRepeat { mode }));
                })
                .checked(snapshot.repeat != RepeatMode::Off),
            )
        }
        BarButton::Like => {
            let ui = snapshot.ui.clone();
            menu.item(
                menu_choice(t!("bar.like"))
                    .icon(au_ui_kit::track_list::like_icon(snapshot.liked.unwrap_or(false)))
                    .checked(snapshot.liked == Some(true))
                    .disabled(snapshot.liked.is_none())
                    .on_click(move |_, _, _| super::commands::toggle_like(&ui)),
            )
        }
        BarButton::Volume => {
            let engine = snapshot.ui.engine.clone();
            let next_muted = !snapshot.muted;
            let (label, icon) = if snapshot.muted {
                (t!("bar.unmute"), IconName::VolumeLoud)
            } else {
                (t!("bar.mute"), IconName::VolumeCross)
            };
            let ui = snapshot.ui.clone();
            menu.submenu_with_icon(
                Some(gpui_kit::component::Icon::new(IconName::VolumeLoud)),
                t!("bar.volume"),
                window,
                cx,
                move |sub, window, _| {
                    let engine = engine.clone();
                    let mut sub = popup_menu(sub, window).item(menu_item(label.clone(), icon, move |_, _| {
                        engine.dispatch(Intent::Playback(PlaybackIntent::SetMuted { on: next_muted }));
                    }));
                    for (id, label) in [
                        ("volume-up", t!("palette.volume-up")),
                        ("volume-down", t!("palette.volume-down")),
                    ] {
                        let ui = ui.clone();
                        sub = sub.item(menu_choice(label).on_click(move |_, _, cx| {
                            let _ = Registry::run(id, None, &ui, cx);
                        }));
                    }
                    sub
                },
            )
        }
        BarButton::Output => {
            let ui = snapshot.ui.clone();
            menu.submenu_with_icon(
                Some(gpui_kit::component::Icon::new(IconName::Speaker)),
                t!("bar.output"),
                window,
                cx,
                move |sub, window, _| populate_output_menu(popup_menu(sub, window), &ui),
            )
        }
        BarButton::Queue => PageAction::QUEUE.overflow(menu, &snapshot.ui, cx),
        BarButton::Lyrics => PageAction::LYRICS.overflow(menu, &snapshot.ui, cx),
        BarButton::Visualizer => PageAction::VISUALIZER.overflow(menu, &snapshot.ui, cx),
        BarButton::Speed => {
            let speed = snapshot.speed;
            let engine = snapshot.ui.engine.clone();
            menu.submenu_with_icon(
                Some(gpui_kit::component::Icon::new(IconName::PlaybackSpeed)),
                t!("bar.speed"),
                window,
                cx,
                move |sub, window, _| populate_speed_menu(popup_menu(sub, window), speed, &engine),
            )
        }
        BarButton::Sleep => {
            let sleep = snapshot.sleep;
            let engine = snapshot.ui.engine.clone();
            let nav_ui = snapshot.ui.nav.clone();
            menu.submenu_with_icon(
                Some(gpui_kit::component::Icon::new(IconName::MoonSleep)),
                t!("bar.sleep"),
                window,
                cx,
                move |sub, window, _| populate_sleep_menu(popup_menu(sub, window), sleep, &engine, &nav_ui),
            )
        }
        BarButton::Mini => {
            let ui = snapshot.ui.clone();
            menu.item(menu_item(t!("bar.mini"), IconName::Pip, move |_, cx| {
                let _ = Registry::run("mini-player", None, &ui, cx);
            }))
        }
    }
}

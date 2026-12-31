//! Fullscreen playback uses the same seek acknowledgement as Now Playing.

use au_contracts::engine::{Intent, PlayStatus, PlaybackIntent, PlaybackSlice};
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, IconSized as _, Sizable as _, SliderEvent, SliderState, icon_button,
    seek_bar, slider_state,
};
use au_ui_kit::loading::{buffering_button, loading_button};
use au_ui_kit::{IconName, Playhead, ROOT_FONT_SIZE, Tokens, t, type_size};
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::{
    AnyElement, Context, Entity, FocusHandle, FontWeight, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Styled as _, Subscription, TestSupportExt as _, Window, div, px, text,
};

use super::{Visualizer, controls::pill_shadow};
use crate::format_time;

pub(super) struct Seek {
    play: u64,
    duration: u32,
    pub focus: FocusHandle,
    pub dragging: bool,
    head: Playhead,
    slider: Entity<SliderState>,
    _events: Subscription,
}

impl Seek {
    fn new(slice: &PlaybackSlice, cx: &mut Context<Visualizer>) -> Self {
        let play = slice.play;
        let duration = slice.duration_ms;
        let slider = slider_state(0.0, duration as f32, 0.0, cx);
        let events = cx.subscribe(&slider, move |view, source, event: &SliderEvent, cx| {
            let Some(seek) = &mut view.seek else { return };
            let engine = view.ui.engine.as_ref();
            let current = engine.slices().playback.borrow().clone();
            if source != seek.slider
                || current.play != play
                || current.duration_ms != duration
                || current.status == PlayStatus::Loading
            {
                return;
            }
            let ms = |value: f32| value.round().clamp(0.0, duration as f32) as u32;
            match event {
                SliderEvent::Change(value) => {
                    seek.dragging = true;
                    view.timeout = None;
                    seek.head.hold(ms(value.end()));
                }
                SliderEvent::Release(value) => {
                    seek.dragging = false;
                    seek.head.let_go(ms(value.end()), engine);
                }
            }
            cx.notify();
        });
        Self {
            play,
            duration,
            focus: cx.focus_handle(),
            dragging: false,
            head: Playhead::default(),
            slider,
            _events: events,
        }
    }
}

impl Visualizer {
    pub(super) fn transport(
        &mut self,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let slice = self.ui.engine.slices().playback.borrow().clone();
        let duration = slice.duration_ms;
        let now = self.ui.engine.mono_ms();
        let seekable = slice.track.is_some() && duration > 0 && slice.status != PlayStatus::Loading && width >= 234.0;
        let mut position = slice.position_at(now);
        let rail = if seekable {
            if self
                .seek
                .as_ref()
                .is_none_or(|seek| seek.play != slice.play || seek.duration != duration)
            {
                self.seek = Some(Seek::new(&slice, cx));
            }
            self.seek.as_mut().map(|seek| {
                position = seek.head.at(&slice, now).min(duration);
                if !seek.dragging && (seek.slider.read(cx).value().end() - position as f32).abs() >= 0.5 {
                    seek.slider
                        .update(cx, |state, cx| state.set_value(position as f32, window, cx));
                }
                div()
                    .id("visualizer-seek")
                    .test_support()
                    .track_focus(&seek.focus)
                    .flex_1()
                    .min_w_0()
                    .child(
                        seek_bar(&seek.slider, t!("now_playing.seek"))
                            .time(move |share| format_time((duration as f32 * share).round() as u32).into()),
                    )
            })
        } else {
            self.seek = None;
            None
        };
        let tokens = Tokens::get(cx);
        let (icon, label) = if matches!(slice.status, PlayStatus::Playing | PlayStatus::Buffering) {
            (IconName::Pause, t!("now_playing.pause"))
        } else {
            (IconName::Play, t!("now_playing.play"))
        };
        let slices = self.ui.engine.slices();
        let has_track = slice.track.is_some();
        let can_start = has_track
            || slices.queue.borrow().count > 0
            || (slices.settings.borrow().autoplay() && slices.library.borrow().tracks > 0);
        let still = !au_ui_kit::motion::Category::Loading.enabled(cx) || !window.is_visible();
        let control = |id: &'static str, icon, label: gpui_kit::SharedString, intent: PlaybackIntent| {
            let play = matches!(intent, PlaybackIntent::Toggle);
            if play && slice.status == PlayStatus::Loading {
                return loading_button(id, t!("now_playing.loading"), 36., 18., tokens, still);
            }
            let engine = self.ui.engine.clone();
            let button = icon_button(id, icon, label).sized(px(36.0), px(19.0));
            let button = if play {
                button.primary().rounded_full().text_color(tokens.accent_ink)
            } else {
                button.text_color(tokens.ink)
            };
            let intent = if play && slice.status == PlayStatus::Failed {
                PlaybackIntent::Play
            } else {
                intent
            };
            let button = button
                .disabled(if play { !can_start } else { !has_track })
                .on_click(move |_, _, _| engine.dispatch(Intent::Playback(intent.clone())));
            if play && slice.status == PlayStatus::Buffering {
                buffering_button("visualizer-play-ring", button, 36., tokens.accent_ink, still)
            } else {
                button.into_any_element()
            }
        };
        let scale = (f32::from(window.rem_size()) / f32::from(ROOT_FONT_SIZE)).max(1.);
        let time_width = if duration < 3_600_000 { 48. } else { 68. };
        let extra = (scale - 1.) * time_width;
        let time = |ms| {
            div()
                .text_size(type_size(12.0))
                .font_features(crate::tabular())
                .text_color(tokens.ink_muted)
                .flex_shrink_0()
                .child(text!(format_time(ms)))
        };
        h_flex()
            .id("visualizer-transport")
            .test_support()
            .occlude()
            .w_full()
            .h(px(height))
            .justify_center()
            .px(px(10.0))
            .gap(px(6.0))
            .bg(tokens.sheet_strong)
            .rounded(px(25.0))
            .border_1()
            .border_color(tokens.sheet_edge)
            .shadow(pill_shadow(tokens))
            .child(control(
                "visualizer-track-previous",
                IconName::SkipPrevious,
                t!("now_playing.previous"),
                PlaybackIntent::Previous,
            ))
            .child(control("visualizer-play", icon, label, PlaybackIntent::Toggle))
            .child(control(
                "visualizer-track-next",
                IconName::SkipNext,
                t!("now_playing.next"),
                PlaybackIntent::Next,
            ))
            .children((slice.track.is_some() && width >= 210.0 + extra).then(|| time(position)))
            .children(rail)
            .children(
                (seekable && width >= 2. * extra + if duration < 3_600_000 { 280.0 } else { 340.0 })
                    .then(|| time(duration)),
            )
            .into_any_element()
    }
}

pub(super) fn watermark(tokens: &Tokens, scale: f32, bottom: f32, opacity: f32) -> AnyElement {
    h_flex()
        .id("visualizer-watermark")
        .test_support()
        .absolute()
        .left(px(16.0 + scale * 16.0))
        .bottom(px(bottom))
        .gap(px(7.0))
        .text_size(px(15.0 + 4.0 * scale))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.ink)
        .opacity(0.82 * opacity)
        .child(
            Icon::new(IconName::AurestiaStar)
                .with_size(px(24.0 + 6.0 * scale))
                .text_color(tokens.accent),
        )
        .child(text!(t!("visualizer.brand")))
        .into_any_element()
}

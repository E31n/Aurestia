//! A timing popover shared by the full page and the side panel.
use std::time::Duration;

use au_contracts::engine::LyricsIntent;
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, IconSized as _, Sizable as _, SliderEvent, SliderState, button, icon_button,
    slider,
};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::{h_flex, popover::Popover, v_flex};
use gpui_kit::{
    Anchor, AnyElement, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _,
    Window, div, px, text,
};

use super::{LyricsView, metrics::format_offset_s};

pub(super) struct Tuning {
    delay: Entity<SliderState>,
    speed: Entity<SliderState>,
    _changes: [Subscription; 2],
    preview: Option<(i32, i32)>,
}

impl LyricsView {
    pub(super) fn set_tuning(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.tuning.is_some() == open {
            return;
        }
        self.tuning = open.then(|| {
            // Both sliders have 100 steps. Delay is in tenths of a second, speed in percentage points.
            let mut control = |delay: bool| {
                let state = cx.new(|_| SliderState::new().min(-50.).max(50.).step(1.).default_value(0.));
                let change = cx.subscribe(&state, move |view, _, event: &SliderEvent, cx| {
                    let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                    let value = value.end().round() as i32;
                    let (offset, drift) = view.requested_timing();
                    // A positive engine offset advances the lyrics. Positive delay postpones them.
                    let timing = if delay { (-100 * value, drift) } else { (offset, value) };
                    if let Some(tuning) = &mut view.tuning {
                        if matches!(event, SliderEvent::Change(_)) {
                            tuning.preview = Some(timing);
                            cx.notify();
                        } else {
                            tuning.preview = None;
                            view.save_timing(timing, cx);
                        }
                    }
                });
                (state, change)
            };
            let (delay, delay_change) = control(true);
            let (speed, speed_change) = control(false);
            Tuning {
                delay,
                speed,
                _changes: [delay_change, speed_change],
                preview: None,
            }
        });
        cx.notify();
    }

    // Clicks and drags can outpace storage. Compose both controls from the latest request.
    fn requested_timing(&self) -> (i32, i32) {
        self.pending_timing.unwrap_or((self.offset_ms, self.drift_percent))
    }

    fn save_timing(&mut self, timing: (i32, i32), cx: &mut Context<Self>) {
        if self.requested_timing() == timing {
            return;
        }
        let (Some(track), Some(key)) = (self.track, self.timing_key.clone()) else {
            return;
        };
        let slices = self.ui.engine.slices();
        let lyrics = slices.lyrics.borrow().clone();
        if self.track != slices.playback.borrow().track.as_ref().map(|song| song.id)
            || self.track != lyrics.track
            || self.timing_key != lyrics.timing_key
        {
            return;
        }
        let (offset_ms, drift_percent) = timing;
        self.pending_timing = Some(timing);
        self.timing_timeout = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = view.update(cx, |view, cx| {
                view.pending_timing = None;
                cx.notify();
            });
        }));
        self.dispatch_lyrics(
            LyricsIntent::SetTiming {
                track,
                key,
                offset_ms,
                drift_percent,
            },
            cx,
        );
    }

    pub(super) fn timing_button(
        &self,
        width: f32,
        tokens: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let timing = self.requested_timing();
        let active = self.tuning.is_some() || timing != (0, 0);
        let trigger = icon_button("lyrics-timing", IconName::Tuning2, t!("lyrics.offset-adjust"))
            .rounded_full()
            .text_color(if active { tokens.accent } else { tokens.ink_muted });
        let mut popover = Popover::new("lyrics-timing-popover")
            .anchor(Anchor::TopRight)
            .offset(px(7.))
            .trigger(trigger)
            .open(self.tuning.is_some())
            .on_open_change(cx.listener(|view, open: &bool, _, cx| view.set_tuning(*open, cx)))
            .p(px(0.))
            .rounded(px(18.));
        if let Some(tuning) = &self.tuning {
            let (offset, drift) = tuning.preview.unwrap_or(timing);
            let delay = offset.saturating_neg();
            for (state, target) in [(&tuning.delay, delay as f32 / 100.), (&tuning.speed, drift as f32)] {
                let target = target.clamp(-50., 50.);
                if state.read(cx).value().end() != target {
                    state.update(cx, |state, cx| state.set_value(target, window, cx));
                }
            }
            let mut surface = tokens.surface_raised;
            surface.a = 1.;
            let viewport = window.viewport_size();
            // The trigger has two more buttons to its right. Keep the surface inside the
            // lyrics column even when aligning right would put it over the album cover.
            let mut column = self.scroll.bounds();
            let height = (viewport.height - (column.top() + px(16.)).max(px(96.))).max(px(80.));
            // The scrolling text column is narrower than the page header on
            // wide layouts. Constrain only panels too narrow for the trigger
            // and dropdown to fit side by side with the other header actions.
            if column.size.width > px(24.) && column.size.width < px(500.) {
                column.origin.x += px(12.);
                column.size.width -= px(24.);
                column.origin.y = px(0.);
                column.size.height = viewport.height;
                popover = popover.boundary(column);
            }
            let width = (width.min(f32::from(viewport.width)) - 24.).clamp(1., 372.);
            popover = popover.bg(surface).child(
                v_flex()
                    .id("lyrics-timing-panel")
                    .test_support()
                    .w(px(width))
                    .max_h(height)
                    .overflow_y_scroll()
                    .p(px(if width < 300. { 12. } else { 18. }))
                    .gap(px(12.))
                    .text_color(tokens.ink)
                    .child(
                        h_flex()
                            .justify_between()
                            .flex_shrink_0()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(text!(t!("lyrics.offset-section")))
                            .child(
                                icon_button("lyrics-timing-close", IconName::Close, t!("lyrics.offset-close"))
                                    .sized(px(26.), px(14.))
                                    .rounded_full()
                                    .on_click(cx.listener(|view, _, _, cx| view.set_tuning(false, cx))),
                            ),
                    )
                    .child(tuning.delay_row(delay, width < 300., tokens, cx))
                    .child(tuning.speed_row(drift, tokens, cx))
                    .child(footer(delay == 0 && drift == 0, tokens, cx)),
            );
        }
        popover.into_any_element()
    }
}

fn section(title: SharedString, value: String, hint: SharedString, tokens: &Tokens) -> gpui_kit::Div {
    v_flex()
        .flex_shrink_0()
        .gap(px(4.))
        .child(
            h_flex()
                .justify_between()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(15.))
                .child(text!(title))
                .child(div().text_color(tokens.accent).text_size(px(17.)).child(text!(value))),
        )
        .child(div().text_size(px(12.)).text_color(tokens.ink_muted).child(text!(hint)))
}

impl Tuning {
    fn delay_row(&self, delay: i32, narrow: bool, tokens: &Tokens, cx: &Context<LyricsView>) -> impl IntoElement {
        let value = format_offset_s(delay);
        let hint = match delay.cmp(&0) {
            std::cmp::Ordering::Less => t!("lyrics.offset-ahead"),
            std::cmp::Ordering::Greater => t!("lyrics.offset-behind"),
            std::cmp::Ordering::Equal => t!("lyrics.offset-normal"),
        };
        let step = |ms: i32| {
            let direction = if ms < 0 {
                t!("lyrics.offset-earlier")
            } else {
                t!("lyrics.offset-later")
            };
            let amount = format_offset_s(ms);
            button(format!("lyrics-step-{ms}"), amount.trim_end_matches(" s").to_owned())
                .small()
                .h(px(30.))
                .px(px(7.))
                .rounded_full()
                .accessibility_label(t!(
                    "lyrics.offset-step",
                    direction = direction.to_string(),
                    amount = amount.trim_start_matches(['+', '−']).to_owned()
                ))
                .on_click(cx.listener(move |view, _, _, cx| {
                    let (offset, drift) = view.requested_timing();
                    view.save_timing((offset.saturating_sub(ms), drift), cx);
                }))
        };
        let bar = div()
            .id("lyrics-delay-slider")
            .test_support()
            .min_w_0()
            .child(slider(&self.delay, t!("lyrics.offset-current", value = value.as_str())).comfortable());
        let mut row = section(t!("lyrics.offset-delay"), value, hint, tokens);
        let mut controls = h_flex()
            .gap(px(6.))
            .justify_between()
            .child(step(-500))
            .child(step(-100));
        if narrow {
            row = row.child(bar.w_full());
            controls = controls.flex_wrap();
        } else {
            controls = controls.child(bar.flex_1());
        }
        row.child(controls.child(step(100)).child(step(500)))
    }

    fn speed_row(&self, drift: i32, tokens: &Tokens, cx: &Context<LyricsView>) -> impl IntoElement {
        let value = format!("{:.2}×", f64::from(100 + drift) / 100.0);
        let hint = match drift.cmp(&0) {
            std::cmp::Ordering::Less => t!("lyrics.speed-behind"),
            std::cmp::Ordering::Greater => t!("lyrics.speed-ahead"),
            std::cmp::Ordering::Equal => t!("lyrics.speed-normal"),
        };
        let step = |faster: bool| {
            let (id, label, spoken, change) = if faster {
                ("lyrics-speed-faster", "+1%", t!("lyrics.speed-faster"), 1)
            } else {
                ("lyrics-speed-slower", "−1%", t!("lyrics.speed-slower"), -1)
            };
            button(id, label)
                .small()
                .h(px(30.))
                .px(px(8.))
                .rounded_full()
                .accessibility_label(spoken)
                .disabled(drift == 50 * change)
                .on_click(cx.listener(move |view, _, _, cx| {
                    let (offset, drift) = view.requested_timing();
                    view.save_timing((offset, (drift + change).clamp(-50, 50)), cx);
                }))
        };
        let bar = slider(&self.speed, t!("lyrics.speed-current", value = value.as_str())).comfortable();
        section(t!("lyrics.speed-section"), value, hint, tokens).child(
            h_flex()
                .gap(px(6.))
                .child(step(false))
                .child(
                    div()
                        .id("lyrics-speed-slider")
                        .test_support()
                        .flex_1()
                        .min_w_0()
                        .child(bar),
                )
                .child(step(true)),
        )
    }
}

fn footer(defaults: bool, tokens: &Tokens, cx: &Context<LyricsView>) -> impl IntoElement {
    h_flex()
        .flex_shrink_0()
        .flex_wrap()
        .justify_end()
        .gap(px(8.))
        .pt(px(12.))
        .border_t_1()
        .border_color(tokens.border_strong)
        .child(
            div()
                .flex_1()
                .min_w(px(130.))
                .text_size(px(12.))
                .text_color(tokens.ink_muted)
                .child(text!(t!("lyrics.offset-saved"))),
        )
        .child(
            h_flex()
                .gap(px(6.))
                .child(
                    button("lyrics-timing-reset", t!("lyrics.offset-reset"))
                        .ghost()
                        .small()
                        .h(px(32.))
                        .icon(IconName::UndoLeftRound)
                        .rounded_full()
                        .disabled(defaults)
                        .on_click(cx.listener(|view, _, _, cx| view.save_timing((0, 0), cx))),
                )
                .child(
                    button("lyrics-timing-done", t!("lyrics.offset-done"))
                        .primary()
                        .small()
                        .h(px(32.))
                        .px(px(14.))
                        .rounded_full()
                        .on_click(cx.listener(|view, _, _, cx| view.set_tuning(false, cx))),
                ),
        )
}

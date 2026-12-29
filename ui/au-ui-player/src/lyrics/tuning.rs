//! A persistent timing strip shared by the full page and the side panel.
use super::{LyricsView, metrics::format_offset_s};
use au_contracts::engine::LyricsIntent;
use au_ui_kit::controls::{Disableable as _, IconSized as _, button, icon_button};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, div, px, text};
use std::time::Duration;

impl LyricsView {
    fn adjust(&mut self, offset_step: i32, speed_step: i32, cx: &mut Context<Self>) {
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
        // Repeated clicks may outpace storage. Compose both controls from the latest request.
        let current = self.pending_timing.unwrap_or((self.offset_ms, self.drift_percent));
        let (offset_ms, drift_percent) = if offset_step == 0 && speed_step == 0 {
            (0, 0)
        } else {
            (
                current.0.saturating_add(offset_step),
                (current.1 + speed_step).clamp(-50, 50),
            )
        };
        if current == (offset_ms, drift_percent) {
            return;
        }
        self.pending_timing = Some((offset_ms, drift_percent));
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

    pub(super) fn tuning_bar(&self, tokens: &Tokens, cx: &Context<Self>) -> AnyElement {
        let (ms, drift) = self.pending_timing.unwrap_or((self.offset_ms, self.drift_percent));
        let value = format_offset_s(ms);
        let speed = format!("{:.2}×", f64::from(100 + drift) / 100.0);
        let controls = |earlier: bool| {
            let direction = if earlier {
                t!("lyrics.offset-earlier")
            } else {
                t!("lyrics.offset-later")
            };
            let mut buttons = h_flex().gap(px(6.)).items_center();
            for step in if earlier { [1000, 100] } else { [-100, -1000] } {
                let amount = format_offset_s(step);
                buttons = buttons.child(
                    button(format!("lyrics-step-{step}"), amount.clone())
                        .min_w(px(60.))
                        .h(px(34.))
                        .accessibility_label(t!(
                            "lyrics.offset-step",
                            direction = direction.to_string(),
                            amount = amount.trim_start_matches(['+', '−']).to_owned()
                        ))
                        .on_click(cx.listener(move |view, _, _, cx| view.adjust(step, 0, cx))),
                );
            }
            v_flex()
                .items_center()
                .gap(px(4.))
                .text_color(tokens.ink_muted)
                .text_size(px(12.))
                .child(text!(
                    id = if earlier { "lyrics-earlier" } else { "lyrics-later" },
                    direction
                ))
                .child(buttons)
        };
        div()
            .w_full()
            .flex_shrink_0()
            .px(px(12.))
            .pb(px(8.))
            .child(
                v_flex()
                    .mx_auto()
                    .max_w(px(360.))
                    .w_full()
                    .p(px(12.))
                    .gap(px(8.))
                    .rounded(px(12.))
                    .bg(tokens.surface_raised)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(tokens.ink)
                                    .text_size(px(14.))
                                    .child(text!(t!("lyrics.offset-current", value = value.as_str()))),
                            )
                            .child(
                                icon_button("lyrics-timing-reset", IconName::UndoLeft, t!("lyrics.offset-reset"))
                                    .sized(px(28.), px(16.))
                                    .on_click(cx.listener(|view, _, _, cx| view.adjust(0, 0, cx))),
                            )
                            .child(
                                icon_button("lyrics-timing-close", IconName::Close, t!("lyrics.offset-close"))
                                    .sized(px(28.), px(16.))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.tuning = false;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .gap(px(12.))
                            .justify_center()
                            .child(controls(true))
                            .child(controls(false)),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(tokens.ink)
                                    .text_size(px(14.))
                                    .child(text!(t!("lyrics.speed-current", value = speed.as_str()))),
                            )
                            .child(
                                button("lyrics-speed-slower", "−1%")
                                    .min_w(px(60.))
                                    .h(px(34.))
                                    .accessibility_label(t!("lyrics.speed-slower"))
                                    .disabled(drift <= -50)
                                    .on_click(cx.listener(|view, _, _, cx| view.adjust(0, -1, cx))),
                            )
                            .child(
                                button("lyrics-speed-faster", "+1%")
                                    .min_w(px(60.))
                                    .h(px(34.))
                                    .accessibility_label(t!("lyrics.speed-faster"))
                                    .disabled(drift >= 50)
                                    .on_click(cx.listener(|view, _, _, cx| view.adjust(0, 1, cx))),
                            ),
                    ),
            )
            .into_any_element()
    }
}

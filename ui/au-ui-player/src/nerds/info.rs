//! Window-bounded output information for the Now Playing format badge.
use super::{
    rate,
    signal::{Signal, Stage, gain_db},
};
use crate::tabular;
use au_contracts::engine::PlaybackSlice;
use au_contracts::model::Track;
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Div, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px, text,
};

pub(crate) struct InfoControls {
    pub close: AnyElement,
    pub expanded: bool,
    pub switch: AnyElement,
}

pub(crate) fn audio_info(
    ui: &UiCx,
    slice: &PlaybackSlice,
    track: &Track,
    tokens: &Tokens,
    (width, height): (f32, f32),
    controls: InfoControls,
) -> AnyElement {
    let signal = Signal::read(ui, slice, track);
    let headline = match (signal.source_rate, signal.device_rate) {
        (Some(from), Some(to)) if from != to => {
            let start = if from >= 1000 && to >= 1000 {
                (from as f64 / 1000.).to_string()
            } else {
                rate(from)
            };
            format!("{start} → {}", rate(to))
        }
        (Some(hz), _) | (None, Some(hz)) => rate(hz),
        _ => t!("audio_info.unknown").to_string(),
    };

    let host = signal.stages.last().map(|s| s.value.clone()).unwrap_or_default();
    let endpoint = slice.output.as_ref().map(|out| out.name.trim()).unwrap_or_default();

    // GPUI's popover snaps to an 8 px window margin. Bound the content too,
    // since positioning alone cannot fit a surface larger than the viewport.
    let w = (width - 24.).clamp(1., 348.);
    let h = (height * 0.5 - 48.).clamp(1., 326.);
    let mut panel = v_flex()
        .id("audio-inspector")
        .test_support()
        .w(px(w))
        .max_h(px(h))
        .min_h_0()
        .overflow_hidden()
        .font_features(tabular())
        .text_size(px(13.))
        .line_height(px(18.))
        .text_color(tokens.ink)
        .child(
            h_flex()
                .w_full()
                .gap(px(4.))
                .pl(px(14.))
                .pr(px(8.))
                .py(px(7.))
                .flex_shrink_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(15.))
                        .child(text!(t!("now_playing.audio-info"))),
                )
                .child(controls.switch)
                .child(controls.close),
        );
    let rule = tokens.ink.opacity(0.12);
    let body = if controls.expanded {
        let mut body = v_flex()
            .id("audio-info-path")
            .test_support()
            .w_full()
            .min_w_0()
            .gap(px(12.))
            .py(px(10.));
        // Lead with the connected device, then follow the stream from the decoder.
        let mut stages = signal.stages.into_iter();
        for (i, stage) in stages.next_back().into_iter().chain(stages).enumerate() {
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .child(section(stage, i, tokens)),
            );
        }
        if !signal.changes.is_empty() {
            let label = if signal.metered {
                t!("audio_info.changed")
            } else {
                t!("audio_info.settings")
            };
            body = body.child(
                v_flex()
                    .w_full()
                    .gap(px(4.))
                    .border_t_1()
                    .border_color(rule)
                    .pt(px(10.))
                    .child(
                        div()
                            .text_color(tokens.accent)
                            .child(text!(id = "audio-changes-label", label)),
                    )
                    .child(
                        div()
                            .text_color(tokens.ink_muted)
                            .child(text!(id = "audio-changes", signal.changes.join(" · "))),
                    ),
            );
        }

        body
    } else {
        let mut metrics = Vec::new();
        if let Some(source) = signal.stages.first() {
            let mut encoding = source.value.to_string();
            if let Some(bits) = slice.format.and_then(|f| f.bit_depth).filter(|b| *b > 0) {
                encoding.push(' ');
                encoding.push_str(&t!("now_playing.nerds-bit", value = bits.to_string()));
            }
            metrics.push((t!("audio_info.source"), SharedString::from(encoding)));
        }
        if signal.metered {
            metrics.push((t!("audio_info.processing"), t!("audio_info.pcm")));
        }
        if let Some(ms) = signal.block_ms {
            metrics.push((
                t!("audio_info.callback"),
                t!("audio_info.block-ms", ms = format!("{ms:.1}")),
            ));
        }

        if let Some(gain) = signal.gain {
            metrics.push((t!("audio_info.replaygain"), gain_db(gain)));
        }

        let mut body = v_flex().w_full().min_w_0().gap(px(6.)).py(px(12.)).child(
            h_flex()
                .w_full()
                .gap(px(8.))
                .justify_between()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(18.))
                        .line_height(px(24.))
                        .child(text!(id = "audio-rate", headline)),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(tokens.accent)
                        .child(text!(id = "audio-host", host.clone())),
                ),
        );
        if !endpoint.is_empty() && endpoint != host.as_ref() {
            body = body.child(
                div()
                    .w_full()
                    .text_color(tokens.ink_muted)
                    .child(text!(id = "audio-device", endpoint.to_owned())),
            );
        }
        let mut rows = v_flex()
            .w_full()
            .gap(px(5.))
            .mt(px(4.))
            .pt(px(10.))
            .border_t_1()
            .border_color(rule);
        for (i, (label, value)) in metrics.into_iter().enumerate() {
            rows = rows.child(
                pair()
                    .child(
                        div()
                            .text_color(tokens.ink_muted)
                            .child(text!(id = ("metric", i), label)),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(text!(id = ("reading", i), value)),
                    ),
            );
        }
        body.child(rows).id("audio-overview").test_support()
    };
    panel = panel.child(
        div()
            .id(if controls.expanded {
                "audio-info-scroll"
            } else {
                "audio-summary-scroll"
            })
            .test_support()
            .w_full()
            .min_w_0()
            .min_h_0()
            .max_h(px((h - 42.).max(1.)))
            .px(px(14.))
            .border_t_1()
            .border_color(rule)
            .overflow_y_scroll()
            .child(body),
    );
    panel.into_any_element()
}

fn section(stage: Stage, i: usize, tokens: &Tokens) -> impl gpui_kit::IntoElement + use<> {
    let mut group = v_flex().id(("audio-stage", i)).w_full().min_w_0().gap(px(6.)).child(
        pair()
            .items_center()
            .child(
                h_flex()
                    .gap(px(7.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        div()
                            .text_color(tokens.accent)
                            .child(Icon::new(stage.icon).with_size(px(16.))),
                    )
                    .child(text!(id = "stage-name", stage.name)),
            )
            .child(
                div()
                    .text_color(tokens.accent)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(id = "stage-value", stage.value)),
            ),
    );
    for (row, (label, value)) in stage.rows.into_iter().enumerate() {
        let mut line = pair().text_color(tokens.ink_muted);
        if let Some(label) = label {
            line = line.child(text!(id = ("detail-name", row), label));
        }
        group = group.child(
            line.child(
                div()
                    .min_w_0()
                    .text_color(tokens.ink)
                    .child(text!(id = ("detail-value", row), value)),
            ),
        );
    }
    group
}

fn pair() -> Div {
    div().w_full().flex().flex_wrap().justify_between().gap_x(px(10.))
}

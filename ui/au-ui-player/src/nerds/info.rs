//! Audio information unfolds around the actual Now Playing seek bar.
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

pub(crate) struct StudioControls {
    pub close: AnyElement,
    pub expanded: bool,
    pub switch: AnyElement,
    pub seek: AnyElement,
}

pub(crate) fn strip(
    ui: &UiCx,
    slice: &PlaybackSlice,
    track: &Track,
    tokens: &Tokens,
    (width, height): (f32, f32),
    controls: StudioControls,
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
        _ => t!("audio_info.studio").to_string(),
    };

    let host = signal.stages.last().map(|s| s.value.clone()).unwrap_or_default();
    let endpoint = slice.output.as_ref().map(|out| out.name.trim()).unwrap_or_default();
    let destination = if host.is_empty() {
        endpoint.to_string()
    } else if endpoint.is_empty() || endpoint == host.as_ref() || width < 400. {
        host.to_string()
    } else {
        format!("{host} · {endpoint}")
    };
    let mut heading = h_flex()
        .w_full()
        .min_w_0()
        .gap(px(8.))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(if width < 380. { 15. } else { 18. }))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text!(id = "studio-rate", headline)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(tokens.accent)
                .text_size(px(12.))
                .child(text!(id = "studio-host", destination)),
        );
    heading = heading.child(controls.switch).child(controls.close);
    let mut strip = v_flex()
        .id("audio-inspector")
        .test_support()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .gap(px(4.))
        .font_features(tabular())
        .text_size(px(14.))
        .line_height(px(20.))
        .child(heading)
        .child(controls.seek);
    let rule = tokens.ink.opacity(0.14);
    if controls.expanded {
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
        let available = (height - 320.).clamp(80., 260.);
        strip = strip.child(
            div()
                .id("audio-info-scroll")
                .test_support()
                .w_full()
                .min_w_0()
                .h(px(available.min(height * 0.34)))
                .border_y_1()
                .border_color(rule)
                .overflow_y_scroll()
                .child(body),
        );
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
                t!("audio_info.studio-block", ms = format!("{ms:.1}")),
            ));
        }

        if let Some(gain) = signal.gain {
            metrics.push((t!("audio_info.replaygain"), gain_db(gain)));
        }
        if (signal.cast || !signal.metered) && width < 400. && !endpoint.is_empty() && endpoint != host.as_ref() {
            metrics.push((t!("audio_info.output"), endpoint.to_owned().into()));
        }
        let cols = if width < 398. && metrics.len() > 2 {
            2
        } else {
            metrics.len().max(1)
        };
        let mut summary = v_flex()
            .w_full()
            .gap(px(6.))
            .py(px(if height < 480. { 4. } else { 10. }))
            .border_y_1()
            .border_color(rule);
        for (i, chunk) in metrics.chunks(cols).enumerate() {
            let mut row = div().flex().w_full().gap(px(8.));
            for (j, (label, value)) in chunk.iter().enumerate() {
                row = row.child(
                    v_flex()
                        .id(("studio-stat", i * cols + j))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(tokens.ink_muted)
                                .child(text!(id = "label", label.clone())),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(if width < 440. { 14. } else { 16. }))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(text!(id = "value", value.clone())),
                        ),
                );
            }
            summary = summary.child(row);
        }
        strip = strip.child(summary);
    }
    strip.into_any_element()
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

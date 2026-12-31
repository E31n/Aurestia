//! The Studio view is part of Now Playing. Transport stays in reach as details scroll.
use super::{
    rate,
    signal::{Signal, Stage},
};
use crate::tabular;
use au_contracts::engine::PlaybackSlice;
use au_contracts::model::Track;
use au_ui_kit::{IconName, Tokens, UiCx, cover::cover, t};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Div, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, linear_color_stop, linear_gradient, px,
    text,
};

pub(crate) struct StudioControls {
    pub close: AnyElement,
    pub expanded: bool,
    pub switch: AnyElement,
    pub transport: AnyElement,
    pub seek: AnyElement,
}

pub(crate) fn panel(
    ui: &UiCx,
    slice: &PlaybackSlice,
    track: &Track,
    tokens: &Tokens,
    (width, height): (f32, f32),
    controls: StudioControls,
) -> AnyElement {
    let signal = Signal::read(ui, slice, track);
    let compact = width < 570.;
    let pad = px(if compact { 16. } else { 32. });
    let space = px(if compact { 12. } else { 20. });
    let cover_side = px(if compact || height < 480. { 44. } else { 68. });
    let artists = track
        .artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let byline = match &track.album {
        Some(a) if !artists.is_empty() && !a.title.is_empty() => format!("{artists}  ·  {}", a.title),
        _ => artists,
    };
    let header = h_flex()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .gap(px(14.))
        .py(space)
        .border_b_1()
        .border_color(tokens.ink.opacity(0.15))
        .child(
            div()
                .size(cover_side)
                .flex_shrink_0()
                .child(cover(track.cover, cover_side).round(px(10.))),
        )
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .gap(px(4.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(if compact { 17. } else { 22. }))
                        .line_height(px(27.))
                        .font_weight(FontWeight::BOLD)
                        .child(text!(id = "studio-title", track.title.clone())),
                )
                .child(
                    div()
                        .truncate()
                        .text_color(tokens.ink_muted)
                        .child(text!(id = "studio-artist", byline)),
                ),
        );
    let transport = div().w(px(160.)).max_w_full().flex_shrink_0().child(controls.transport);
    let mut bottom = None;
    let header = if compact {
        bottom = Some(
            h_flex()
                .w_full()
                .justify_center()
                .flex_shrink_0()
                .py(px(8.))
                .child(transport),
        );
        header
    } else {
        header.child(transport)
    };

    let headline = match (signal.source_rate, signal.device_rate) {
        (Some(from), Some(to)) if from != to => {
            let start = if from >= 1000 && to >= 1000 {
                (from as f64 / 1000.).to_string()
            } else {
                rate(from)
            };
            format!("{start}  →  {}", rate(to))
        }
        (Some(hz), _) | (None, Some(hz)) => rate(hz),
        _ => t!("audio_info.studio").to_string(),
    };
    let title = if signal.cast {
        t!("audio_info.studio-cast")
    } else if signal.device_rate.is_some() {
        if slice
            .output
            .as_ref()
            .is_some_and(|d| d.kind == au_contracts::audio::OutputKind::Speakers)
        {
            t!("audio_info.studio-output")
        } else {
            t!("audio_info.destination")
        }
    } else {
        t!("audio_info.studio-source")
    };
    let output = signal.stages.last().map(|s| s.value.clone()).unwrap_or_default();
    let mut hero = v_flex()
        .gap(px(6.))
        .w_full()
        .flex_shrink_0()
        .child(
            pair()
                .items_center()
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.accent)
                        .child(text!(id = "studio-output-caption", title.to_uppercase())),
                )
                .child(
                    div()
                        .text_color(tokens.ink_muted)
                        .child(text!(id = "studio-host", output)),
                ),
        )
        .child(
            div()
                .text_size(px(if compact { 32. } else { 46. }))
                .line_height(px(if compact { 42. } else { 56. }))
                .font_weight(FontWeight::BOLD)
                .child(text!(id = "studio-rate", headline)),
        );
    hero = hero.child(controls.seek);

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
    if let Some(volume) = signal
        .stages
        .iter()
        .find(|s| matches!(s.icon, IconName::VolumeLoud | IconName::VolumeCross))
    {
        metrics.push((t!("audio_info.volume"), volume.value.clone()));
    }
    let mut summary = v_flex()
        .w_full()
        .flex_shrink_0()
        .gap(px(12.))
        .pb(space)
        .border_b_1()
        .border_color(tokens.ink.opacity(0.15));
    for (i, chunk) in metrics.chunks(if compact { 2 } else { 4 }).enumerate() {
        let mut row = div().flex().w_full().gap(px(10.)).justify_between();
        for (j, (label, value)) in chunk.iter().enumerate() {
            row = row.child(
                v_flex()
                    .id(("studio-stat", i * 4 + j))
                    .min_w_0()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(tokens.ink_muted)
                            .child(text!(id = "label", label.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(if compact { 16. } else { 19. }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(text!(id = "value", value.clone())),
                    ),
            );
        }
        summary = summary.child(row);
    }

    let mut body = v_flex()
        .id("audio-info-path")
        .test_support()
        .w_full()
        .flex_shrink_0()
        .min_w_0()
        .font_features(tabular())
        .gap(space)
        .py(space);
    if !controls.expanded {
        body = body.child(hero).child(summary);
        let mut lines = Vec::new();
        let mut push = |label: SharedString, value: SharedString| {
            let index = lines.len();
            lines.push(
                pair()
                    .child(
                        div()
                            .text_color(tokens.ink_muted)
                            .child(text!(id = ("studio-label", index), label)),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(text!(id = ("studio-value", index), value)),
                    ),
            );
        };
        for stage in &signal.stages {
            match stage.icon {
                IconName::Soundwave => {
                    let value = stage
                        .rows
                        .first()
                        .map_or_else(|| stage.value.clone(), |(_, v)| v.clone());
                    push(stage.name.clone(), value);
                }
                IconName::Tuning3 => {
                    for (label, value) in &stage.rows {
                        if let Some(label) = label
                            && (*label == t!("audio_info.replaygain")
                                || *label == t!("audio_info.eq")
                                || (!signal.metered && *label == t!("audio_info.leveling")))
                        {
                            push(label.clone(), value.clone());
                        }
                    }
                }
                IconName::Screencast | IconName::Speaker if signal.cast || !signal.metered => {
                    if let Some(device) = slice.output.as_ref().filter(|d| !d.name.is_empty()) {
                        push(t!("audio_info.output"), device.name.clone().into());
                    }
                }
                _ => {}
            }
        }
        body = body.child(v_flex().gap(px(8.)).w_full().flex_shrink_0().children(lines));
    } else {
        let mut stages = signal.stages.into_iter();
        let decoder = stages.next();
        let output = stages.next_back();
        // Keep source and device together; the processing and gain details follow.
        let mut source = div().flex().w_full().gap(space).flex_shrink_0().min_w_0();
        let across = width >= 730.;
        if !across {
            source = source.flex_col();
        }
        for (i, stage) in decoder.into_iter().chain(output).enumerate() {
            let col = div().min_w_0().child(section(stage, i, tokens));
            source = source.child(if across { col.flex_1() } else { col.w_full() });
        }
        body = body.child(source);
        for (i, stage) in stages.enumerate() {
            body = body.child(
                div()
                    .border_t_1()
                    .border_color(tokens.ink.opacity(0.12))
                    .pt(space)
                    .flex_shrink_0()
                    .child(section(stage, i + 2, tokens)),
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
                    .gap(px(5.))
                    .border_t_1()
                    .border_color(tokens.ink.opacity(0.15))
                    .pt(space)
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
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
    }
    let studio = v_flex()
        .id("audio-inspector")
        .test_support()
        .w_full()
        .max_w(px(880.))
        .h_full()
        .max_h(px(if controls.expanded || compact {
            height
        } else {
            height.min(580.)
        }))
        .min_h_0()
        .min_w_0()
        .px(pad)
        .text_size(px(14.))
        .line_height(px(20.))
        .text_color(tokens.ink)
        .child(header.child(controls.switch).child(controls.close))
        .child(
            div()
                .id("audio-info-scroll")
                .test_support()
                .w_full()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(body),
        )
        .children(bottom);
    div()
        .size_full()
        .min_h_0()
        .flex()
        .justify_center()
        .bg(linear_gradient(
            135.,
            linear_color_stop(tokens.surface, 0.),
            linear_color_stop(tokens.background, 1.),
        ))
        .child(
            div()
                .size_full()
                .flex()
                .justify_center()
                .items_center()
                .bg(linear_gradient(
                    215.,
                    linear_color_stop(tokens.accent.opacity(0.13), 0.),
                    linear_color_stop(tokens.background.opacity(0.), 0.64),
                ))
                .child(studio),
        )
        .into_any_element()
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

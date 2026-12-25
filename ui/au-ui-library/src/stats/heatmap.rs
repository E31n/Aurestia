//! The listening heat map, drawn with plain elements and a text alternative.

use std::collections::BTreeMap;

use au_contracts::engine::{DayTotal, StatsReport};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px, text,
};

use crate::mixes::with_alpha;
use crate::stats::time::{
    day_number, format_listening_time, format_yyyymmdd, heat_level, split_yyyymmdd, weekday_from_yyyymmdd,
    weekday_label, yyyymmdd_from_days,
};

const MAX_WEEKS: usize = 12;
const DAY_CELL: f32 = 16.0;
const HOUR_BAR_HEIGHT: f32 = 96.0;

pub(crate) fn heatmap(report: &StatsReport, tokens: &Tokens) -> AnyElement {
    let mut totals: BTreeMap<i32, u64> = BTreeMap::new();
    for DayTotal { day, listened_ms } in &report.by_day {
        if split_yyyymmdd(*day).is_some() {
            *totals.entry(*day).or_insert(0) += *listened_ms;
        }
    }
    let active: Vec<(i32, u64)> = totals
        .iter()
        .filter(|(_, ms)| **ms > 0)
        .map(|(day, ms)| (*day, *ms))
        .collect();
    let hours: Vec<u64> = (0..24).map(|hour| report.by_hour.get(hour).copied().unwrap_or(0)).collect();
    let hour_total: u64 = hours.iter().sum();

    let heading = div()
        .w_full()
        .text_size(px(16.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text!(id = "heatmap-title", t!("discover.heatmap-title")));
    let mut panel = v_flex()
        .id("heatmap")
        .test_support()
        .w_full()
        .gap_4()
        .p_4()
        .rounded(px(12.0))
        .bg(tokens.surface)
        .border_1()
        .border_color(tokens.border)
        .child(heading);

    if active.is_empty() && hour_total == 0 {
        return panel
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(id = "heatmap-empty", t!("discover.heatmap-empty"))),
            )
            .into_any_element();
    }

    let summary = if active.is_empty() {
        t!("discover.heatmap-summary-empty")
    } else {
        let (peak_day, _) = active.iter().copied().max_by_key(|(_, ms)| *ms).unwrap_or((0, 0));
        let peak_hour_text = if hour_total > 0 {
            let hour = hours
                .iter()
                .enumerate()
                .max_by_key(|(_, ms)| **ms)
                .map(|(hour, _)| hour)
                .unwrap_or(0);
            format!("{hour:02}:00")
        } else {
            "—".to_owned()
        };
        t!(
            "discover.heatmap-summary",
            days = active.len(),
            peak_day = format_yyyymmdd(peak_day),
            peak_hour = peak_hour_text
        )
    };
    panel = panel.child(
        div()
            .w_full()
            .text_size(px(13.0))
            .text_color(tokens.ink_muted)
            .child(text!(id = "heatmap-summary", summary)),
    );

    let day_body: AnyElement = if active.is_empty() {
        empty_note("heatmap-day-empty", tokens)
    } else {
        day_chart(&totals, &active, tokens)
    };
    panel = panel.child(
        v_flex()
            .w_full()
            .gap_2()
            .child(sub_heading("heatmap-by-day", t!("discover.heatmap-by-day")))
            .child(day_body),
    );

    let hour_body: AnyElement = if hour_total == 0 {
        empty_note("heatmap-hour-empty", tokens)
    } else {
        hour_chart(&hours, tokens)
    };
    panel = panel
        .child(
            v_flex()
                .w_full()
                .gap_2()
                .child(sub_heading("heatmap-by-hour", t!("discover.heatmap-by-hour")))
                .child(hour_body),
        )
        .child(legend(tokens));
    panel.into_any_element()
}

fn sub_heading(id: &'static str, label: SharedString) -> AnyElement {
    div()
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .child(text!(id = id, label))
        .into_any_element()
}

fn empty_note(id: &'static str, tokens: &Tokens) -> AnyElement {
    div()
        .w_full()
        .text_size(px(12.0))
        .text_color(tokens.ink_muted)
        .child(text!(id = id, t!("discover.heatmap-empty")))
        .into_any_element()
}

fn day_chart(totals: &BTreeMap<i32, u64>, active: &[(i32, u64)], tokens: &Tokens) -> AnyElement {
    let max_ms = active.iter().map(|(_, ms)| *ms).max().unwrap_or(0);
    let min_day = active.first().map(|(day, _)| *day).unwrap_or(0);
    let max_day = active.last().map(|(day, _)| *day).unwrap_or(0);
    let min_ord = day_number(min_day).unwrap_or(0);
    let max_ord = day_number(max_day).unwrap_or(0);
    let first_weekday = weekday_from_yyyymmdd(min_day).unwrap_or(0) as i64;
    let last_weekday = weekday_from_yyyymmdd(max_day).unwrap_or(0) as i64;
    let mut first_week = min_ord - first_weekday;
    let last_week = max_ord - last_weekday;
    let max_weeks = i64::try_from(MAX_WEEKS).unwrap_or(12);
    let weeks = ((last_week - first_week) / 7 + 1).clamp(1, max_weeks) as usize;
    if weeks == MAX_WEEKS {
        first_week = last_week - (max_weeks - 1) * 7;
    }

    let mut labels = v_flex().flex_shrink_0().gap(px(3.0));
    for weekday in 0..7_usize {
        labels = labels.child(
            div()
                .h(px(DAY_CELL))
                .w(px(24.0))
                .flex()
                .items_center()
                .text_size(px(10.0))
                .text_color(tokens.ink_subtle)
                .child(text!(id = ("heatmap-weekday", weekday), weekday_label(weekday))),
        );
    }

    let mut columns = h_flex().items_start().gap(px(3.0));
    for week in 0..weeks {
        let start = first_week + week as i64 * 7;
        let mut column = v_flex().gap(px(3.0));
        for weekday in 0..7_i64 {
            let day = yyyymmdd_from_days(start + weekday);
            let ms = totals.get(&day).copied().unwrap_or(0);
            let level = heat_level(ms, max_ms);
            let colour = heat_colour(level, tokens);
            let label = t!(
                "discover.heatmap-day-cell",
                day = format_yyyymmdd(day),
                time = format_listening_time(ms).to_string()
            );
            column = column.child(
                div()
                    .id(("heatmap-day", day.max(0) as usize))
                    .test_support()
                    .role(Role::Image)
                    .aria_label(label)
                    .size(px(DAY_CELL))
                    .rounded(px(3.0))
                    .bg(colour),
            );
        }
        columns = columns.child(column);
    }

    h_flex()
        .w_full()
        .items_start()
        .gap_3()
        .child(labels)
        .child(columns)
        .into_any_element()
}

fn hour_chart(hours: &[u64], tokens: &Tokens) -> AnyElement {
    let max = hours.iter().copied().max().unwrap_or(0);
    let mut row = h_flex().w_full().items_end().gap_1();
    for (hour, &ms) in hours.iter().enumerate() {
        let level = heat_level(ms, max).max(1);
        let height = if ms == 0 || max == 0 {
            2.0
        } else {
            ((ms as f32 / max as f32) * HOUR_BAR_HEIGHT).max(4.0)
        };
        let colour = if ms == 0 {
            tokens.surface_raised
        } else {
            heat_colour(level, tokens)
        };
        let label = t!(
            "discover.heatmap-hour-cell",
            hour = format!("{hour:02}"),
            time = format_listening_time(ms).to_string()
        );
        row = row.child(
            v_flex()
                .id(("heatmap-hour", hour))
                .test_support()
                .role(Role::Image)
                .aria_label(label)
                .min_w(px(8.0))
                .flex_1()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .w_full()
                        .h(px(HOUR_BAR_HEIGHT))
                        .flex()
                        .items_end()
                        .justify_center()
                        .child(div().w(px(10.0)).h(px(height)).rounded(px(3.0)).bg(colour)),
                )
                .child(
                    div()
                        .text_size(px(9.0))
                        .text_color(tokens.ink_subtle)
                        .child(text!(id = ("heatmap-hour-tick", hour), format!("{hour:02}"))),
                ),
        );
    }
    row.into_any_element()
}

fn legend(tokens: &Tokens) -> AnyElement {
    let mut row = h_flex().items_center().gap_1();
    row = row.child(
        div()
            .text_size(px(11.0))
            .text_color(tokens.ink_muted)
            .child(text!(id = "heatmap-legend-low", t!("discover.heatmap-legend-low"))),
    );
    for level in 0..=4_u8 {
        row = row.child(
            div()
                .size(px(10.0))
                .rounded(px(2.0))
                .bg(heat_colour(level, tokens)),
        );
    }
    row.child(
        div()
            .text_size(px(11.0))
            .text_color(tokens.ink_muted)
            .child(text!(id = "heatmap-legend-high", t!("discover.heatmap-legend-high"))),
    )
    .into_any_element()
}

fn heat_colour(level: u8, tokens: &Tokens) -> Hsla {
    match level {
        0 => tokens.surface_raised,
        1 => with_alpha(tokens.accent, 0.25),
        2 => with_alpha(tokens.accent, 0.45),
        3 => with_alpha(tokens.accent, 0.7),
        _ => tokens.accent,
    }
}

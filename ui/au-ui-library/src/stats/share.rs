//! The listening summary picture, drawn from theme tokens only.

use au_contracts::engine::{Ranked, StatsReport};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, TestSupportExt as _, div, px, text,
};

use crate::stats::time::format_listening_time;

const SHARE_ROWS: usize = 3;

pub(super) fn share_picture(
    report: &StatsReport,
    range: SharedString,
    tokens: &Tokens,
    close: AnyElement,
) -> AnyElement {
    let picture = v_flex()
        .id("stats-share-picture")
        .test_support()
        .w(px(380.0))
        .p_5()
        .gap_4()
        .rounded(px(16.0))
        .bg(tokens.surface_raised)
        .border_1()
        .border_color(tokens.border)
        .child(div().w(px(48.0)).h(px(4.0)).rounded(px(2.0)).bg(tokens.accent))
        .child(
            div()
                .w_full()
                .truncate()
                .text_size(px(12.0))
                .text_color(tokens.ink_muted)
                .child(text!(id = "share-range", range)),
        )
        .child(
            h_flex()
                .w_full()
                .items_start()
                .gap_5()
                .child(summary_stat(
                    t!("discover.stat-total-time"),
                    format_listening_time(report.listened_ms).to_string(),
                    "share-time",
                    tokens,
                ))
                .child(summary_stat(
                    t!("discover.stat-plays"),
                    report.plays.to_string(),
                    "share-plays",
                    tokens,
                )),
        )
        .child(share_list(
            t!("discover.share-top-songs"),
            &report.top_tracks,
            "share-song",
            tokens,
        ))
        .child(share_list(
            t!("discover.share-top-artists"),
            &report.top_artists,
            "share-artist",
            tokens,
        ))
        .child(
            v_flex()
                .w_full()
                .gap_1()
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(tokens.ink_subtle)
                        .child(text!(id = "share-footer", t!("discover.share-footer"))),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(tokens.ink_muted)
                        .child(text!(id = "share-note", t!("discover.share-note"))),
                ),
        );

    v_flex()
        .id("stats-share")
        .test_support()
        .w_full()
        .gap_2()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text!(id = "stats-share-title", t!("discover.share-title"))),
                )
                .child(close),
        )
        .child(picture)
        .into_any_element()
}

fn summary_stat(label: SharedString, value: String, prefix: &'static str, tokens: &Tokens) -> AnyElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_size(px(11.0))
                .text_color(tokens.ink_muted)
                .child(text!(id = ElementId::Name(format!("{prefix}-label").into()), label)),
        )
        .child(
            div()
                .text_size(px(18.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text!(id = ElementId::Name(format!("{prefix}-value").into()), value)),
        )
        .into_any_element()
}

fn share_list(title: SharedString, items: &[Ranked], prefix: &'static str, tokens: &Tokens) -> AnyElement {
    let mut list = v_flex().w_full().gap_1().child(
        div()
            .text_size(px(12.0))
            .font_weight(FontWeight::SEMIBOLD)
            .child(text!(id = ElementId::Name(format!("{prefix}-heading").into()), title)),
    );
    if items.is_empty() {
        list = list.child(
            div()
                .text_size(px(11.0))
                .text_color(tokens.ink_muted)
                .child(text!(id = ElementId::Name(format!("{prefix}-empty").into()), t!("discover.top-empty"))),
        );
    } else {
        for (index, item) in items.iter().take(SHARE_ROWS).enumerate() {
            let plays = t!("discover.play-count", count = item.plays).to_string();
            list = list.child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.0))
                            .child(text!(
                                id = ElementId::NamedInteger(format!("{prefix}-name").into(), index as u64),
                                item.name.clone()
                            )),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.0))
                            .text_color(tokens.ink_muted)
                            .child(text!(
                                id = ElementId::NamedInteger(format!("{prefix}-plays").into(), index as u64),
                                plays
                            )),
                    ),
            );
        }
    }
    list.into_any_element()
}

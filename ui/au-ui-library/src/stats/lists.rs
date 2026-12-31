//! The totals and ranked lists of the statistics page.

use au_contracts::engine::{Intent, PlayTarget, QueueIntent, Ranked, Start, StatsReport};
use au_contracts::ids::TrackId;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{IconName, Sizable as _, card};
use au_ui_kit::cover::cover;
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::{Icon, ThemeStyled as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window,
    div, px, text,
};

use crate::stats::time::format_listening_time;
use crate::tracks::ui::FocusPool;

pub(crate) const TOP_ROWS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RankedKind {
    Track,
    Artist,
    Album,
}

impl RankedKind {
    fn prefix(self) -> &'static str {
        match self {
            Self::Track => "stat-track",
            Self::Artist => "stat-artist",
            Self::Album => "stat-album",
        }
    }
}

pub(crate) struct RankCard<'a> {
    pub(crate) heading: SharedString,
    pub(crate) items: &'a [Ranked],
    pub(crate) kind: RankedKind,
    pub(crate) pool: &'a FocusPool,
    pub(crate) tokens: &'a Tokens,
    pub(crate) ui: &'a UiCx,
}

impl RankCard<'_> {
    pub(crate) fn render(self, window: &Window, cx: &App) -> AnyElement {
        let RankCard {
            heading,
            items,
            kind,
            pool,
            tokens,
            ui,
        } = self;
        let prefix = kind.prefix();
        let mut list = v_flex().w_full().gap_1().child(
            div()
                .w_full()
                .pb_1()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text!(id = ElementId::Name(format!("{prefix}-heading").into()), heading)),
        );
        if items.is_empty() {
            list = list.child(
                div()
                    .w_full()
                    .py_2()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(
                        id = ElementId::Name(format!("{prefix}-empty").into()),
                        t!("discover.top-empty")
                    )),
            );
        } else {
            for (index, item) in items.iter().take(TOP_ROWS).enumerate() {
                let focus = pool.get(index).clone();
                let click_focus = focus.clone();
                let check_focus = focus.clone();
                let click_id = item.id;
                let click_ui = ui.clone();
                let key_ui = ui.clone();
                let meta = format!(
                    "{} · {}",
                    t!("discover.play-count", count = item.plays),
                    format_listening_time(item.listened_ms)
                );
                let label = format!("{} — {meta}", item.name);
                let mut row = h_flex()
                    .id((prefix, index))
                    .test_support()
                    .relative()
                    .role(Role::Button)
                    .key_context("AuButton")
                    .aria_label(SharedString::from(label))
                    .track_focus(&focus)
                    .tab_index(0)
                    .w_full()
                    .h(px(52.0))
                    .px(px(6.0))
                    .gap_2()
                    .items_center()
                    .rounded(px(8.0))
                    .hover(|style| style.bg(tokens.surface_raised))
                    .on_click(move |_: &ClickEvent, window, cx| {
                        window.focus(&click_focus, cx);
                        activate_rank(&click_ui, kind, click_id, cx);
                    })
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if event.is_held {
                            return;
                        }
                        let key = event.keystroke.key.as_str();
                        let space = key == "space" || key == " " || event.keystroke.key_char.as_deref() == Some(" ");
                        if key == "enter" || space {
                            activate_rank(&key_ui, kind, click_id, cx);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    })
                    .child(
                        div()
                            .w(px(14.))
                            .flex_shrink_0()
                            .text_size(px(12.))
                            .text_color(if index == 0 { tokens.accent } else { tokens.ink_muted })
                            .child((index + 1).to_string()),
                    )
                    .child(cover(item.cover, px(36.0)).round(px(if kind == RankedKind::Artist { 18. } else { 6. })))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.0))
                            .child(div().w_full().truncate().text_size(px(13.0)).child(text!(
                                id = ElementId::NamedInteger(format!("{prefix}-name").into(), index as u64),
                                item.name.clone()
                            )))
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(tokens.ink_muted)
                                    .child(text!(
                                        id = ElementId::NamedInteger(format!("{prefix}-meta").into(), index as u64),
                                        meta
                                    )),
                            ),
                    );
                if check_focus.is_focused(window) && window.last_input_was_keyboard() {
                    row = row.focus_ring_style(window, cx);
                }
                list = list.child(row);
            }
        }
        card(cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(220.0))
            .child(list)
            .into_any_element()
    }
}

fn activate_rank(ui: &UiCx, kind: RankedKind, id: i64, cx: &mut App) {
    match kind {
        RankedKind::Track => ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(id)]),
            start: Start::First,
            shuffle: None,
        })),
        RankedKind::Artist => ui.nav.go(
            Route {
                kind: RouteKind::Artist,
                id: Some(id),
                text: None,
            },
            cx,
        ),
        RankedKind::Album => ui.nav.go(
            Route {
                kind: RouteKind::Album,
                id: Some(id),
                text: None,
            },
            cx,
        ),
    }
}

pub(crate) fn stat_cards(report: &StatsReport, tokens: &Tokens, cx: &App) -> AnyElement {
    let entries = [
        (
            t!("discover.stat-total-time"),
            format_listening_time(report.listened_ms).to_string(),
        ),
        (t!("discover.stat-plays"), report.plays.to_string()),
        (
            t!("discover.stat-streak"),
            t!("discover.streak-days", count = report.streak_days).to_string(),
        ),
        (t!("discover.stat-discovered"), report.discovered.to_string()),
    ];
    let icons = [
        IconName::ClockCircle,
        IconName::Play,
        IconName::Chart2,
        IconName::StarsMinimalistic,
    ];
    let mut row = h_flex().w_full().flex_shrink_0().flex_wrap().items_stretch().gap_4();
    for (index, (label, value)) in entries.iter().enumerate() {
        row = row.child(
            card(cx)
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(144.0))
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Icon::new(icons[index])
                                .with_size(gpui_kit::component::Size::Size(px(16.)))
                                .text_color(tokens.accent),
                        )
                        .text_size(px(13.0))
                        .text_color(tokens.ink_muted)
                        .child(text!(id = ("stat-label", index), label.clone())),
                )
                .child(
                    div()
                        .text_size(px(25.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text!(id = ("stat-value", index), value.clone())),
                ),
        );
    }
    row.into_any_element()
}

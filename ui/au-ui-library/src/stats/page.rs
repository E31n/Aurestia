//! The statistics page: totals, ranked lists, a heat map and a shareable summary.

use au_contracts::engine::{Query, QueryResult, StatsRange, StatsReport};
use au_contracts::nav::Route;
use au_ui_kit::controls::{IconName, Sizable as _, button, chip, empty_state, skeleton};
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Task,
    TestSupportExt as _, Window, div, px, text,
};

use crate::mixes::{DiscoverTab, discover_tabs};
use crate::stats::heatmap::heatmap;
use crate::stats::lists::{RankCard, RankedKind, TOP_ROWS, stat_cards};
use crate::stats::share::share_picture;
use crate::tracks::ui::{FocusPool, page_header};

const RANGES: [StatsRange; 4] = [StatsRange::Week, StatsRange::Month, StatsRange::Year, StatsRange::All];

pub(super) fn open(_route: Route, ui: UiCx, _window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| StatsView::new(ui, cx)).into()
}

struct StatsView {
    ui: UiCx,
    range: StatsRange,
    report: Option<StatsReport>,
    revision: u64,
    generation: u64,
    share_open: bool,
    song_focus: FocusPool,
    artist_focus: FocusPool,
    album_focus: FocusPool,
    _task: Option<Task<()>>,
}

impl StatsView {
    fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let mut view = Self {
            ui,
            range: StatsRange::Week,
            report: None,
            revision,
            generation: 0,
            share_open: false,
            song_focus: FocusPool::default(),
            artist_focus: FocusPool::default(),
            album_focus: FocusPool::default(),
            _task: None,
        };
        let slice = view.ui.engine.slices().library.clone();
        follow(&slice, cx, |view: &mut Self, slice, cx| {
            if slice.revision != view.revision {
                view.revision = slice.revision;
                view.load(cx);
            }
        });
        view.load(cx);
        view
    }

    fn set_range(&mut self, range: StatsRange, cx: &mut Context<Self>) {
        if range == self.range {
            return;
        }
        self.range = range;
        self.load(cx);
        cx.notify();
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let range = self.range;
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |view, cx| {
            let answer = engine.query(Query::Stats { range }).await;
            let _ = view.update(cx, move |view, cx| {
                if view.generation != generation {
                    return;
                }
                match answer {
                    Ok(QueryResult::Stats(report)) => view.report = Some(report),
                    Ok(_) | Err(_) => {
                        if view.report.is_none() {
                            view.report = Some(StatsReport::default());
                        }
                    }
                }
                cx.notify();
            });
        });
        self._task = Some(task);
    }

    fn range_selector(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = h_flex()
            .id("stats-ranges")
            .test_support()
            .role(Role::Group)
            .aria_label(t!("discover.stats-range-label"))
            .items_center()
            .gap_1();
        for range in RANGES {
            let on = range == self.range;
            row = row.child(
                chip(range_button_id(range), range_label(range), on)
                    .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| view.set_range(range, cx))),
            );
        }
        div().flex_shrink_0().child(row).into_any_element()
    }

    fn body(&self, tokens: &Tokens, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(report) = self.report.as_ref() else {
            return loading_body();
        };
        if report_is_empty(report) {
            return empty_state(
                IconName::Chart2,
                t!("discover.stats-empty-title"),
                t!("discover.stats-empty-help"),
            )
            .into_any_element();
        }
        let mut content = v_flex()
            .id("stats-scroll")
            .test_support()
            .relative()
            .size_full()
            .w_full()
            .overflow_y_scroll()
            .gap_5()
            .p(px(2.0))
            .child(stat_cards(report, tokens, cx));
        if self.share_open {
            let close = button("stats-share-close", t!("discover.share-close"))
                .small()
                .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                    view.share_open = false;
                    cx.notify();
                }));
            content = content.child(share_picture(
                report,
                range_label(self.range),
                tokens,
                close.into_any_element(),
            ));
        }
        content
            .child(self.top_cards(report, tokens, window, cx))
            .child(heatmap(report, tokens))
            .into_any_element()
    }

    fn top_cards(&self, report: &StatsReport, tokens: &Tokens, window: &Window, cx: &App) -> AnyElement {
        let songs = RankCard {
            heading: t!("discover.top-songs"),
            items: &report.top_tracks,
            kind: RankedKind::Track,
            pool: &self.song_focus,
            tokens,
            ui: &self.ui,
        };
        let artists = RankCard {
            heading: t!("discover.top-artists"),
            items: &report.top_artists,
            kind: RankedKind::Artist,
            pool: &self.artist_focus,
            tokens,
            ui: &self.ui,
        };
        let albums = RankCard {
            heading: t!("discover.top-albums"),
            items: &report.top_albums,
            kind: RankedKind::Album,
            pool: &self.album_focus,
            tokens,
            ui: &self.ui,
        };
        h_flex()
            .w_full()
            .flex_wrap()
            .items_start()
            .gap_4()
            .child(songs.render(window, cx))
            .child(artists.render(window, cx))
            .child(albums.render(window, cx))
            .into_any_element()
    }
}

impl Render for StatsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        if let Some(report) = &self.report {
            self.song_focus.ensure(report.top_tracks.len().min(TOP_ROWS), cx);
            self.artist_focus.ensure(report.top_artists.len().min(TOP_ROWS), cx);
            self.album_focus.ensure(report.top_albums.len().min(TOP_ROWS), cx);
        }
        let share_button = button("stats-share-button", t!("discover.share-button"))
            .small()
            .icon(IconName::Share)
            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                view.share_open = !view.share_open;
                cx.notify();
            }));
        let selector = self.range_selector(cx);
        let body = self.body(&tokens, window, cx);
        v_flex()
            .size_full()
            .gap_4()
            .p_6()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .child(discover_tabs(DiscoverTab::Stats, &self.ui, &tokens))
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .items_end()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(page_header(t!("discover.stats-title"), t!("discover.stats-subtitle"))),
                    )
                    .child(share_button),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(tokens.ink_muted)
                            .child(text!(id = "stats-local-note", t!("discover.stats-local-note"))),
                    )
                    .child(selector),
            )
            .child(div().flex_1().min_h_0().w_full().child(body))
    }
}

fn report_is_empty(report: &StatsReport) -> bool {
    report.plays == 0
        && report.listened_ms == 0
        && report.streak_days == 0
        && report.discovered == 0
        && report.top_tracks.is_empty()
        && report.top_artists.is_empty()
        && report.top_albums.is_empty()
        && report.by_day.iter().all(|day| day.listened_ms == 0)
        && report.by_hour.iter().all(|&ms| ms == 0)
}

fn range_button_id(range: StatsRange) -> &'static str {
    match range {
        StatsRange::Week => "stats-range-week",
        StatsRange::Month => "stats-range-month",
        StatsRange::Year => "stats-range-year",
        _ => "stats-range-all",
    }
}

fn range_label(range: StatsRange) -> SharedString {
    match range {
        StatsRange::Week => t!("discover.range-week"),
        StatsRange::Month => t!("discover.range-month"),
        StatsRange::Year => t!("discover.range-year"),
        _ => t!("discover.range-all"),
    }
}

fn loading_body() -> AnyElement {
    v_flex()
        .w_full()
        .gap_5()
        .child(h_flex().w_full().gap_3().children((0..4).map(|_| {
            v_flex()
                .flex_1()
                .gap_2()
                .child(skeleton(px(80.0), px(12.0)))
                .child(skeleton(px(120.0), px(24.0)))
        })))
        .child(skeleton(px(760.0), px(180.0)))
        .into_any_element()
}

//! Downloads: what is saved, how much space it takes and what is on its way.

mod error;
mod format;
mod rows;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use au_contracts::engine::{DownloadIntent, DownloadsSlice, Intent, Query, QueryResult};
use au_contracts::ids::{CoverId, TrackId};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants as _, IconName, button, empty_state};
use au_ui_kit::{Registry, Tokens, UiCx, follow, t};
use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled, Window, div, px, text, uniform_list,
};

pub(crate) use self::format::format_bytes;

const ROW_HEIGHT: f32 = 80.0;

/// Registers the downloads page.
pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Downloads, open);
}

fn open(_route: Route, ui: UiCx, _window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| DownloadsView::new(ui, cx)).into()
}

pub(super) struct DownloadsView {
    ui: UiCx,
    covers: BTreeMap<TrackId, Option<CoverId>>,
    resolved: BTreeSet<TrackId>,
}

impl DownloadsView {
    fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            ui,
            covers: BTreeMap::new(),
            resolved: BTreeSet::new(),
        };
        let downloads = view.ui.engine.slices().downloads.clone();
        follow(&downloads, cx, |view: &mut Self, slice, cx| {
            view.load_covers(&slice, cx);
        });
        let system = view.ui.engine.slices().system.clone();
        follow(&system, cx, |_: &mut Self, _, _| {});
        let settings = view.ui.engine.slices().settings.clone();
        follow(&settings, cx, |_: &mut Self, _, _| {});
        let slice = view.ui.engine.slices().downloads.borrow().clone();
        view.load_covers(&slice, cx);
        view
    }

    fn load_covers(&mut self, slice: &DownloadsSlice, cx: &mut Context<Self>) {
        let mut missing: Vec<TrackId> = slice
            .items
            .iter()
            .map(|item| item.track)
            .filter(|track| !self.resolved.contains(track))
            .collect();
        missing.sort();
        missing.dedup();
        if missing.is_empty() {
            return;
        }
        for track in &missing {
            self.resolved.insert(*track);
        }
        let engine = self.ui.engine.clone();
        cx.spawn(async move |view, cx| {
            if let Ok(QueryResult::Tracks(page)) = engine.query(Query::TracksByIds { ids: missing }).await {
                let covers: Vec<(TrackId, Option<CoverId>)> =
                    page.items.into_iter().map(|track| (track.id, track.cover)).collect();
                let _ = view.update(cx, move |view, cx| {
                    for (track, cover) in covers {
                        view.covers.insert(track, cover);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn bar(&self, slice: &DownloadsSlice, tokens: &Tokens) -> impl IntoElement {
        let paused = slice.paused;
        let engine = self.ui.engine.clone();
        let toggle = button(
            "downloads-pause-all",
            if paused {
                t!("downloads.resume-all")
            } else {
                t!("downloads.pause-all")
            },
        )
        .on_click(move |_, _, _| {
            let intent = if paused {
                DownloadIntent::ResumeAll
            } else {
                DownloadIntent::PauseAll
            };
            engine.dispatch(Intent::Download(intent));
        });
        let used = format_bytes(slice.used_bytes);
        let cache_used = format_bytes(slice.cache_bytes);
        let cache_limit = format_bytes(slice.cache_limit);
        let cache_text = t!(
            "downloads.cache-of",
            used = cache_used.as_str(),
            limit = cache_limit.as_str()
        );
        let mut stats = h_flex()
            .flex_wrap()
            .gap_x_4()
            .gap_y_1()
            .child(div().id("downloads-stat-used").child(text!(SharedString::from(used))))
            .child(stat("downloads-stat-cache", t!("downloads.cache-label"), cache_text));
        if let Some(free) = slice.free_bytes {
            stats = stats.child(stat(
                "downloads-stat-free",
                t!("downloads.free-label"),
                format_bytes(free).into(),
            ));
        }
        let action = (paused || !slice.items.is_empty()).then(|| toggle.into_any_element());
        crate::page::header(t!("downloads.downloads-label"), stats, action, tokens)
    }

    fn empty_placeholder(&self) -> impl IntoElement {
        let nav = self.ui.nav.clone();
        empty_state(
            IconName::CloudDownload,
            t!("downloads.empty-title"),
            t!("downloads.empty-help"),
        )
        .action(
            button("downloads-empty-library", t!("downloads.empty-action"))
                .primary()
                .on_click(move |_, _, cx| {
                    nav.go(
                        Route {
                            kind: RouteKind::Tracks,
                            id: None,
                            text: None,
                        },
                        cx,
                    );
                }),
        )
    }
}

fn stat(id: &'static str, label: SharedString, value: SharedString) -> impl IntoElement {
    h_flex().id(id).gap_1().child(text!(label)).child(text!(value))
}

impl Render for DownloadsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let slice = self.ui.engine.slices().downloads.borrow().clone();
        let bar = self.bar(&slice, &tokens);
        let body: AnyElement = if slice.items.is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(self.empty_placeholder())
                .into_any_element()
        } else {
            let count = slice.items.len();
            let list = uniform_list(
                "downloads-list",
                count,
                cx.processor(
                    |view: &mut DownloadsView,
                     range: Range<usize>,
                     _window: &mut Window,
                     cx: &mut Context<DownloadsView>| view.render_rows(range, cx),
                ),
            )
            .size_full();
            div().size_full().child(list).into_any_element()
        };
        crate::page::page(window, &tokens)
            .text_size(px(14.0))
            .child(bar)
            .child(div().flex_1().min_h_0().relative().child(body))
    }
}

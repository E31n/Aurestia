//! Downloads: what is saved, how much space it takes and what is on its way.

mod error;
mod format;
mod rows;

use std::collections::BTreeMap;
use std::ops::Range;

use au_contracts::engine::{DownloadIntent, DownloadsSlice, Intent, Query, QueryResult};
use au_contracts::ids::{CoverId, TrackId};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, IconName, button, clear_playback_cache_button, empty_state,
};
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
    loading: bool,
}

impl DownloadsView {
    fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        follow(&ui.engine.slices().downloads, cx, |_: &mut Self, _, _| {});
        follow(&ui.engine.slices().system, cx, |_: &mut Self, _, _| {});
        follow(&ui.engine.slices().settings, cx, |_: &mut Self, _, _| {});
        Self {
            ui,
            covers: BTreeMap::new(),
            loading: false,
        }
    }

    /// Resolve only the visible tracks. Progress updates can arrive many times a second.
    fn load_covers(&mut self, slice: &DownloadsSlice, range: Range<usize>, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let visible = range.filter_map(|i| slice.items.get(i).map(|item| item.track));
        let mut missing: Vec<_> = visible
            .clone()
            .filter(|track| !self.covers.contains_key(track))
            .collect();
        if missing.is_empty() {
            return;
        }
        missing.sort_unstable();
        missing.dedup();
        if self.covers.len() + missing.len() > 256 {
            let keep: std::collections::BTreeSet<_> = visible.collect();
            self.covers.retain(|track, _| keep.contains(track));
        }
        // Remember missing artwork too, so it does not cause another read every frame.
        self.covers.extend(missing.iter().map(|&id| (id, None)));
        self.loading = true;
        let engine = self.ui.engine.clone();
        cx.spawn(async move |view, cx| {
            let answer = engine.query(Query::TracksByIds { ids: missing }).await;
            let _ = view.update(cx, move |view, cx| {
                view.loading = false;
                if let Ok(QueryResult::Tracks(page)) = answer {
                    view.covers
                        .extend(page.items.into_iter().map(|track| (track.id, track.cover)));
                }
                cx.notify();
            });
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
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(stat("downloads-stat-cache", t!("downloads.cache-label"), cache_text))
                    .child(
                        clear_playback_cache_button("downloads-clear-cache", &self.ui).disabled(slice.cache_bytes == 0),
                    ),
            );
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
            // The virtual list must read its rows from the same snapshot as its count.
            let rows = slice.clone();
            let list = uniform_list(
                "downloads-list",
                count,
                cx.processor(
                    move |view: &mut DownloadsView,
                          range: Range<usize>,
                          window: &mut Window,
                          cx: &mut Context<DownloadsView>| {
                        view.render_rows(&rows, range, crate::page::narrow(window), cx)
                    },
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

//! Virtual list view of albums, paged like the cover grid.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use au_contracts::engine::{AlbumFilter, AlbumSort, Query, QueryResult};
use au_contracts::model::Album;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ContextMenuExt, skeleton};
use au_ui_kit::cover::cover;
use au_ui_kit::grid::{AlbumSource, CoverSelection};
use au_ui_kit::pagination::Pagination;
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    ParentElement as _, Render, Role, ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled as _, Task,
    TestSupportExt as _, UniformListScrollHandle, Window, div, point, px, text, uniform_list,
};

use crate::tracks::ui::format_duration_ms;

const PAGE_SIZE: u32 = 200;
const MAX_PAGES: usize = 5;
const SETTLE: Duration = Duration::from_millis(60);
const ROW_HEIGHT: f32 = 60.0;
const COVER_SIDE: f32 = 44.;

type OnTotal = Rc<dyn Fn(u64, u32, &mut App)>;

pub(super) struct AlbumList {
    ui: UiCx,
    filter: AlbumFilter,
    sort: AlbumSort,
    query_gen: u64,
    on_total: OnTotal,
    total: Option<u32>,
    page: usize,
    pages: BTreeMap<u32, Vec<Album>>,
    in_flight: HashMap<u32, InFlight>,
    tasks: HashMap<u32, Task<()>>,
    visible: Range<usize>,
    direction_down: bool,
    revision: u64,
    generation: u64,
    failed: BTreeSet<u32>,
    selection: CoverSelection,
    focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
    rest: Option<Task<()>>,
}

struct InFlight {
    generation: u64,
    query_gen: u64,
    revision: u64,
}

impl AlbumList {
    pub(super) fn new(
        ui: UiCx,
        filter: AlbumFilter,
        sort: AlbumSort,
        query_gen: u64,
        on_total: impl Fn(u64, u32, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let mut list = Self {
            ui,
            filter,
            sort,
            query_gen,
            on_total: Rc::new(on_total),
            total: None,
            page: 0,
            pages: BTreeMap::new(),
            in_flight: HashMap::new(),
            tasks: HashMap::new(),
            visible: 0..0,
            direction_down: true,
            revision,
            generation: 0,
            failed: BTreeSet::new(),
            selection: CoverSelection::default(),
            focus_handle: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            rest: None,
        };
        let slice = list.ui.engine.slices().library.clone();
        follow(&slice, cx, |list: &mut Self, slice, cx| {
            list.on_revision(slice.revision, cx);
        });
        list.request_page(0, cx);
        list
    }

    pub(super) fn set_query(&mut self, filter: AlbumFilter, sort: AlbumSort, query_gen: u64, cx: &mut Context<Self>) {
        self.filter = filter;
        self.sort = sort;
        self.query_gen = query_gen;
        self.revision = self.ui.engine.slices().library.borrow().revision;
        self.total = None;
        self.page = 0;
        self.pages.clear();
        self.failed.clear();
        self.in_flight.clear();
        self.tasks.clear();
        self.visible = 0..0;
        self.direction_down = true;
        self.selection = CoverSelection::default();
        self.rest = None;
        self.scroll.0.borrow().base_handle.set_offset(point(px(0.0), px(0.0)));
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.request_page(0, cx);
        cx.notify();
    }

    fn pagination(&self) -> Pagination {
        Pagination::new(self.page, self.rows_count())
    }

    fn change_page(&mut self, index: usize, cx: &mut Context<Self>) {
        self.page = Pagination::new(index, self.rows_count()).index();
        self.visible = 0..0;
        self.direction_down = true;
        self.selection = CoverSelection::default();
        self.rest = None;
        self.failed.clear();
        self.in_flight.clear();
        self.tasks.clear();
        self.pages.clear();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        let first = self.pagination().range().start as u32 / PAGE_SIZE;
        self.request_page(first, cx);
        cx.notify();
    }

    fn item(&self, row: usize) -> Option<&Album> {
        let page = (row / PAGE_SIZE as usize) as u32;
        let offset = row % PAGE_SIZE as usize;
        self.pages.get(&page).and_then(|items| items.get(offset))
    }

    fn rows_count(&self) -> usize {
        self.total.unwrap_or(0) as usize
    }

    fn clamp_selection(&mut self) {
        self.selection.clamp(self.rows_count());
    }

    fn on_revision(&mut self, revision: u64, cx: &mut Context<Self>) {
        if revision <= self.revision {
            return;
        }
        self.revision = revision;
        self.selection = CoverSelection::default();
        self.pages.clear();
        self.failed.clear();
        self.in_flight.clear();
        self.tasks.clear();
        self.rest = None;
        let mut pages = self.visible_pages();
        if pages.is_empty() || self.total == Some(0) {
            pages.push(self.pagination().range().start as u32 / PAGE_SIZE);
        }
        for page in pages {
            self.request_page(page, cx);
        }
    }

    fn visible_rows(&mut self, rows: Range<usize>, cx: &mut Context<Self>) {
        let end = match self.total {
            Some(total) => rows.end.min(total as usize),
            None => rows.end,
        };
        let start = rows.start.min(end);
        let range = start..end;
        if range == self.visible {
            return;
        }
        if range.start > self.visible.start {
            self.direction_down = true;
        } else if range.start < self.visible.start {
            self.direction_down = false;
        }
        self.visible = range;
        let needed = self.needed_pages();
        self.cancel_unneeded(&needed);
        let missing = self.missing_pages(&needed);
        if missing.is_empty() {
            return;
        }
        self.rest = Some(cx.spawn(async move |list, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = list.update(cx, |list, cx| {
                let needed = list.needed_pages();
                list.cancel_unneeded(&needed);
                for page in list.missing_pages(&needed) {
                    list.request_page(page, cx);
                }
            });
        }));
    }

    fn request_page(&mut self, page: u32, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let query_gen = self.query_gen;
        let revision = self.revision;
        self.in_flight.insert(
            page,
            InFlight {
                generation,
                query_gen,
                revision,
            },
        );
        self.tasks.remove(&page);
        let query = Query::Albums {
            filter: self.filter.clone(),
            sort: self.sort,
            offset: page * PAGE_SIZE,
            limit: PAGE_SIZE,
        };
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |list, cx| {
            let answer = engine.query(query).await;
            let _ = list.update(cx, |list, cx| {
                let matches = list.in_flight.get(&page).is_some_and(|flight| {
                    flight.generation == generation && flight.query_gen == query_gen && flight.revision == revision
                });
                if !matches {
                    return;
                }
                list.in_flight.remove(&page);
                if query_gen != list.query_gen || revision != list.revision {
                    return;
                }
                let Ok(QueryResult::Albums(data)) = answer else {
                    list.failed.insert(page);
                    cx.notify();
                    return;
                };
                let total = data.total;
                list.pages.insert(page, data.items);
                list.total = Some(total);
                let page_count = total.div_ceil(PAGE_SIZE);
                let obsolete: Vec<u32> = list.pages.keys().copied().filter(|old| *old >= page_count).collect();
                for old in obsolete {
                    list.pages.remove(&old);
                }
                if list.pagination().index() != list.page {
                    list.change_page(list.pagination().index(), cx);
                }
                list.clamp_selection();
                let on_total = list.on_total.clone();
                on_total(query_gen, total, cx);
                cx.notify();
            });
        });
        self.tasks.insert(page, task);
        self.trim(page);
    }

    fn visible_pages(&self) -> Vec<u32> {
        if self.visible.is_empty() {
            return Vec::new();
        }
        let start = (self.visible.start / PAGE_SIZE as usize) as u32;
        let last = self.visible.end.saturating_sub(1);
        let end = (last / PAGE_SIZE as usize) as u32;
        (start..=end).collect()
    }

    fn needed_pages(&self) -> Vec<u32> {
        let mut pages = self.visible_pages();
        if pages.is_empty() {
            return pages;
        }
        let inside = |page: u32| {
            self.total.is_none()
                || self
                    .pagination()
                    .range()
                    .contains(&(page as usize * PAGE_SIZE as usize))
        };
        let extra = if self.direction_down {
            pages.last().copied().and_then(|last| last.checked_add(1))
        } else {
            pages.first().copied().and_then(|first| first.checked_sub(1))
        };
        if let Some(extra) = extra
            && inside(extra)
            && !pages.contains(&extra)
        {
            pages.push(extra);
        }
        pages.truncate(MAX_PAGES);
        pages
    }

    fn missing_pages(&self, needed: &[u32]) -> Vec<u32> {
        needed
            .iter()
            .copied()
            .filter(|page| {
                !self.failed.contains(page) && !self.pages.contains_key(page) && !self.in_flight.contains_key(page)
            })
            .collect()
    }

    fn cancel_unneeded(&mut self, needed: &[u32]) {
        let stale: Vec<u32> = self
            .in_flight
            .iter()
            .filter(|(page, flight)| {
                flight.query_gen != self.query_gen || flight.revision != self.revision || !needed.contains(page)
            })
            .map(|(page, _)| *page)
            .collect();
        for page in stale {
            self.in_flight.remove(&page);
            self.tasks.remove(&page);
        }
    }

    fn trim(&mut self, keep: u32) {
        loop {
            let unique: BTreeSet<u32> = self.pages.keys().chain(self.in_flight.keys()).copied().collect();
            if unique.len() <= MAX_PAGES {
                break;
            }
            let mut victim: Option<(usize, u32)> = None;
            for page in unique {
                if page == keep {
                    continue;
                }
                let distance = self.distance(page);
                if victim.is_none_or(|(best, _)| distance > best) {
                    victim = Some((distance, page));
                }
            }
            let Some((_, page)) = victim else {
                break;
            };
            self.pages.remove(&page);
            self.in_flight.remove(&page);
            self.tasks.remove(&page);
        }
    }

    fn distance(&self, page: u32) -> usize {
        let start = page as usize * PAGE_SIZE as usize;
        let end = start.saturating_add(PAGE_SIZE as usize);
        if self.visible.is_empty() {
            return start;
        }
        if end <= self.visible.start {
            self.visible.start.saturating_sub(end).saturating_add(1)
        } else if start >= self.visible.end {
            start.saturating_sub(self.visible.end).saturating_add(1)
        } else {
            0
        }
    }

    fn open_index(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(album) = self.item(index) else {
            cx.notify();
            return;
        };
        let route = Route {
            kind: RouteKind::Album,
            id: Some(album.id.0),
            text: None,
        };
        self.ui.nav.go(route, cx);
    }

    fn move_selection(&mut self, key: &str, mods: gpui_kit::Modifiers, cx: &mut Context<Self>) {
        let page = self.pagination().range();
        let total = page.end;
        if page.is_empty() {
            return;
        }
        let next = match self.selection.cursor() {
            _ if key == "home" => page.start,
            _ if key == "end" => total - 1,
            None => page.start,
            Some(current) if key == "down" => (current + 1).min(total - 1),
            Some(current) => current.saturating_sub(1).max(page.start),
        };
        self.selection.select(next, mods, true, cx);
        self.scroll.scroll_to_item(next - page.start, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let page = self.pagination().range();
        if mods.alt || page.is_empty() {
            return;
        }
        if self.selection.shortcut_in(event, page, cx) {
            cx.notify();
        } else if matches!(key, "up" | "down" | "home" | "end") {
            self.move_selection(key, mods, cx);
        } else if key == "enter" && !mods.modified() && !event.is_held {
            if self.selection.multiple() {
                self.selection.play(
                    &self.ui,
                    self.revision,
                    Rc::new(AlbumSource::new(self.filter.clone()).sort(self.sort)),
                    window,
                    cx,
                );
            } else if let Some(index) = self.selection.cursor() {
                self.open_index(index, cx);
            }
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}

impl Render for AlbumList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        if self.failed.contains(&0) && self.total.is_none() {
            return crate::page::retry("albums-retry", cx, |list, cx| {
                list.failed.remove(&0);
                list.request_page(0, cx);
            });
        }
        let row_count = match self.total {
            Some(_) => self.pagination().range().len(),
            None => 8,
        };
        let list = uniform_list(
            "album-list-rows",
            row_count,
            cx.processor(
                move |list: &mut AlbumList, range: Range<usize>, window: &mut Window, cx: &mut Context<AlbumList>| {
                    let start = list.pagination().range().start;
                    let range = start + range.start..start + range.end;
                    list.visible_rows(range.clone(), cx);
                    let tokens = *Tokens::get(cx);
                    let mut rows = Vec::with_capacity(range.len());
                    let source = Rc::new(AlbumSource::new(list.filter.clone()).sort(list.sort));
                    let mut offered_retry = false;
                    for index in range {
                        if let Some(album) = list.item(index) {
                            let title = SharedString::from(album.title.clone());
                            let artist = album_artist(album);
                            let year = album.year.map(|year| year.to_string());
                            let count = (album.track_count > 0).then(|| t!("kit.songs", count = album.track_count));
                            let duration = (album.duration_ms > 0).then(|| format_duration_ms(album.duration_ms));
                            let cover_id = album.cover;
                            let selected = list.selection.contains(index);
                            let (hover, watch_hover) =
                                au_ui_kit::controls::hover_response(("list-hover", index).into(), window, cx);
                            let highlight = list.selection.highlight(index, window, cx);
                            let menu = list.selection.menu(
                                &list.ui,
                                list.revision,
                                source.clone(),
                                index,
                                Route {
                                    kind: RouteKind::Album,
                                    id: Some(album.id.0),
                                    text: None,
                                },
                            );
                            let art = div()
                                .id(("album-list-cover", index))
                                .test_support()
                                .relative()
                                .size(px(COVER_SIDE))
                                .flex_shrink_0()
                                .rounded(px(6.))
                                .overflow_hidden()
                                .child(cover(cover_id, px(COVER_SIDE)))
                                .children(list.selection.checkbox(
                                    ("album-list-check", index),
                                    &title,
                                    COVER_SIDE,
                                    &list.focus_handle,
                                    |list| &mut list.selection,
                                    cx,
                                ))
                                .on_click(cx.listener(move |list, event: &ClickEvent, window, cx| {
                                    window.focus(&list.focus_handle, cx);
                                    cx.stop_propagation();
                                    if list.selection.click_cover(index, event.modifiers(), cx) {
                                        list.open_index(index, cx);
                                    }
                                    cx.notify();
                                }));
                            let mut label = format!("{title} — {artist}");
                            for value in [year.as_deref(), count.as_deref(), duration.as_deref()]
                                .into_iter()
                                .flatten()
                            {
                                label.push_str(", ");
                                label.push_str(value);
                            }
                            let click = cx.listener(
                                move |list: &mut AlbumList,
                                      event: &ClickEvent,
                                      window: &mut Window,
                                      cx: &mut Context<AlbumList>| {
                                    window.focus(&list.focus_handle, cx);
                                    if list.selection.click_title(index, event.modifiers(), cx) {
                                        list.open_index(index, cx);
                                    }
                                    cx.notify();
                                },
                            );
                            let mut row = h_flex()
                                .id(("album-list-row", index))
                                .test_support()
                                .role(Role::Button)
                                .aria_label(label)
                                .aria_selected(selected)
                                .when(list.selection.cursor() == Some(index), |this| {
                                    this.aria_active_descendant()
                                })
                                .w_full()
                                .h(px(ROW_HEIGHT))
                                .px(px(8.0))
                                .gap_3()
                                .items_center()
                                .rounded(px(8.0))
                                .cursor_pointer()
                                .when(highlight > 0., |this| this.bg(tokens.accent_fill().opacity(highlight)))
                                .on_hover(watch_hover)
                                .when(!selected && highlight == 0., |this| {
                                    this.bg(tokens.surface.opacity(hover))
                                })
                                .when(!selected && list.selection.cursor() == Some(index), |this| {
                                    this.bg(tokens.hover)
                                })
                                .on_click(click)
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |list, _, window, cx| {
                                        window.focus(&list.focus_handle, cx);
                                        if !list.selection.contains(index) {
                                            list.selection.select(index, Default::default(), false, cx);
                                            cx.notify();
                                        }
                                    }),
                                )
                                .child(art)
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(14.0))
                                                .text_color(tokens.ink)
                                                .child(text!(title)),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(12.0))
                                                .text_color(tokens.ink_muted)
                                                .child(text!(artist)),
                                        ),
                                );
                            // Reserve each column even if the source lacks a year or duration.
                            let field = |width, value: Option<SharedString>| {
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .justify_end()
                                    .w(px(width))
                                    .text_size(px(13.0))
                                    .text_color(tokens.ink_muted)
                                    .children(value.map(|value| text!(value)))
                            };
                            let narrow = crate::page::narrow(window);
                            if !narrow {
                                row = row.child(field(52., year.map(Into::into)));
                            }
                            row = row.child(field(84., count));
                            if !narrow {
                                row = row.child(field(68., duration.map(Into::into)));
                            }
                            rows.push(
                                row.context_menu(move |popup, window, cx| menu.clone().apply(popup, window, cx))
                                    .into_any_element(),
                            );
                        } else if list.failed.contains(&((index / PAGE_SIZE as usize) as u32)) {
                            let page = (index / PAGE_SIZE as usize) as u32;
                            if offered_retry {
                                rows.push(div().h(px(ROW_HEIGHT)).into_any_element());
                                continue;
                            }
                            offered_retry = true;
                            let retry = au_ui_kit::controls::button(("album-retry", index), t!("downloads.retry"))
                                .on_click(cx.listener(move |list, _: &ClickEvent, _, cx| {
                                    list.failed.remove(&page);
                                    list.request_page(page, cx);
                                    cx.notify();
                                }));
                            rows.push(
                                h_flex()
                                    .w_full()
                                    .h(px(ROW_HEIGHT))
                                    .gap_2()
                                    .child(text!(t!("discover.load-failed")))
                                    .child(retry)
                                    .into_any_element(),
                            );
                        } else {
                            rows.push(
                                h_flex()
                                    .w_full()
                                    .h(px(ROW_HEIGHT))
                                    .px(px(8.0))
                                    .gap_3()
                                    .items_center()
                                    .child(skeleton(px(44.0), px(44.0)))
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .gap_1()
                                            .child(skeleton(px(220.0), px(12.0)))
                                            .child(skeleton(px(140.0), px(10.0))),
                                    )
                                    .into_any_element(),
                            );
                        }
                    }
                    rows
                },
            ),
        )
        .size_full()
        .track_scroll(&self.scroll);

        let mut outer = div()
            .id("album-list")
            .key_context("CoverGrid")
            .test_support()
            .role(Role::List)
            .aria_label(t!("library.albums-title"))
            .track_focus(&self.focus_handle)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|list, _, window, cx| {
                    window.focus(&list.focus_handle, cx);
                }),
            )
            .on_key_down(cx.listener(|list, event: &KeyDownEvent, window, cx| {
                list.on_key(event, window, cx);
            }))
            .relative()
            .size_full()
            .text_color(tokens.ink)
            .child(list);
        if self.focus_handle.is_focused(window) && window.last_input_was_keyboard() {
            outer = outer.focus_ring_style(window, cx);
        }
        self.pagination().wrap(outer, &cx.entity(), Self::change_page)
    }
}

fn album_artist(album: &Album) -> SharedString {
    album
        .artist
        .as_ref()
        .map(|artist| SharedString::from(artist.name.clone()))
        .unwrap_or_else(|| {
            if album.compilation {
                t!("library.various-artists")
            } else {
                t!("kit.unknown-artist")
            }
        })
}

//! One playlist: its cover and facts, its conflict banner, then its songs.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use au_contracts::engine::{Intent, PlaylistIntent, Query, QueryResult, Spot};
use au_contracts::ids::{CoverId, PlaylistId, SourceId};
use au_contracts::model::{Playlist, SyncState};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants as _, IconName, button, empty_state, field_state};
use au_ui_kit::pagination::Pagination;
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled, Subscription, Task, TestSupportExt as _, UniformListScrollHandle,
    Window, div, px, text, uniform_list,
};

use crate::tracks::ui::{Load, detail_loading};

use super::common::conflict_banner;
use super::logic::{PAGE_SIZE, PItem, PlaylistSort};
use super::rows;

pub(super) fn open(id: PlaylistId, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let input = field_state(t!("playlists.name-placeholder"), window, cx);
    cx.new(|cx| PlaylistView::new(id, ui, input, cx)).into()
}

pub(super) struct PlaylistView {
    pub(super) ui: UiCx,
    pub(super) id: PlaylistId,
    pub(super) playlist: Load<Playlist>,
    pub(super) sources: Option<Vec<SourceId>>,
    pub(super) revision: u64,
    pub(super) generation: u64,
    pub(super) total: Option<u32>,
    page: usize,
    pub(super) pages: BTreeMap<u32, Vec<PItem>>,
    pub(super) in_flight: BTreeSet<u32>,
    pub(super) _tasks: BTreeMap<u32, Task<()>>,
    pub(super) _meta_task: Option<Task<()>>,
    pub(super) sort: Option<PlaylistSort>,
    pub(super) selected: BTreeSet<u32>,
    pub(super) anchor: Option<u32>,
    pub(super) focus: BTreeMap<usize, FocusHandle>,
    pub(super) sorted: Vec<u32>,
    pub(super) selection: OnceCell<Rc<[Spot]>>,
    failed: bool,
    pub(super) scroll: UniformListScrollHandle,
    pub(super) input: Entity<InputState>,
    pub(super) renaming: bool,
    pub(super) _input: Subscription,
}

impl PlaylistView {
    fn new(id: PlaylistId, ui: UiCx, input: Entity<InputState>, cx: &mut Context<Self>) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let events = cx.subscribe(&input, |view: &mut Self, _input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.save_rename(cx);
            }
        });
        let mut view = Self {
            ui,
            id,
            playlist: Load::Loading,
            sources: None,
            revision,
            generation: 0,
            total: None,
            page: 0,
            pages: BTreeMap::new(),
            in_flight: BTreeSet::new(),
            _tasks: BTreeMap::new(),
            _meta_task: None,
            sort: None,
            selected: BTreeSet::new(),
            anchor: None,
            focus: BTreeMap::new(),
            sorted: Vec::new(),
            selection: OnceCell::new(),
            failed: false,
            scroll: UniformListScrollHandle::new(),
            input,
            renaming: false,
            _input: events,
        };
        let slice = view.ui.engine.slices().library.clone();
        follow(&slice, cx, |view: &mut Self, slice, cx| {
            if slice.revision != view.revision {
                view.revision = slice.revision;
                view.refresh(cx);
            }
        });
        follow(&view.ui.engine.slices().sources, cx, |_, _, _| {});
        view.refresh(cx);
        view
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self._tasks.clear();
        self._meta_task = None;
        self.in_flight.clear();
        self.pages.clear();
        self.failed = false;
        self.sorted.clear();
        self.selection.take();
        self.selected.clear();
        self.anchor = None;
        let id = self.id;
        let engine = self.ui.engine.clone();
        self.total = None;
        self.sources = None;
        let task = cx.spawn(async move |view, cx| {
            let answer = engine.query(Query::Playlists).await;
            let sources = super::sources::load(engine.as_ref()).await.remove(&id);
            let _ = view.update(cx, move |view, cx| {
                if view.generation != generation {
                    return;
                }
                let found = match answer {
                    Ok(QueryResult::Playlists(list)) => list.into_iter().find(|playlist| playlist.id == id),
                    _ => {
                        view.failed = true;
                        cx.notify();
                        return;
                    }
                };
                match found {
                    Some(playlist) => {
                        let total = playlist.track_count;
                        view.sources = sources;
                        view.playlist = Load::Ready(playlist);
                        view.total = Some(total);
                        let page = Pagination::new(view.page, total as usize);
                        if page.index() != view.page {
                            view.change_page(page.index(), cx);
                        }
                        if total > 0 {
                            view.request_page(0, generation, cx);
                        }
                        view.selection.take();
                        view.selected.clear();
                        view.anchor = None;
                        if total > 0 && view.sort.is_some() {
                            view.fill_pages(generation, cx);
                        }
                    }
                    None => {
                        view.playlist = Load::Missing;
                        view.total = Some(0);
                    }
                }
                cx.notify();
            });
        });
        self._meta_task = Some(task);
    }

    pub(super) fn request_page(&mut self, page: u32, generation: u64, cx: &mut Context<Self>) {
        if self.failed || self.pages.contains_key(&page) || self.in_flight.contains(&page) || self.in_flight.len() >= 4
        {
            return;
        }
        self._tasks.retain(|key, _| self.in_flight.contains(key));
        self.in_flight.insert(page);
        let id = self.id;
        let engine = self.ui.engine.clone();
        let offset = page * PAGE_SIZE;
        let query = Query::PlaylistItems {
            id,
            offset,
            limit: PAGE_SIZE,
        };
        let task = cx.spawn(async move |view, cx| {
            let answer = engine.query(query).await;
            let _ = view.update(cx, move |view, cx| {
                if view.generation != generation {
                    return;
                }
                view.in_flight.remove(&page);
                if let Ok(QueryResult::Tracks(data)) = answer {
                    if data.offset != offset
                        || data.items.len() != data.total.saturating_sub(offset).min(PAGE_SIZE) as usize
                    {
                        view.failed = true;
                        cx.notify();
                        return;
                    }
                    view.total = Some(data.total);
                    let page_index = Pagination::new(view.page, data.total as usize).index();
                    if view.page != page_index {
                        view.change_page(page_index, cx);
                    }
                    view.selection.take();
                    view.sorted.clear();
                    let items = data
                        .items
                        .into_iter()
                        .enumerate()
                        .map(|(i, track)| PItem {
                            index: offset + i as u32,
                            track,
                        })
                        .collect();
                    view.pages.insert(page, items);
                    view.pages.retain(|page, _| page * PAGE_SIZE < data.total.max(1));
                    view.fill_pages(generation, cx);
                } else {
                    view.failed = true;
                }
                cx.notify();
            });
        });
        self._tasks.insert(page, task);
    }

    /// Sorting needs the whole playlist. A range selection only needs the
    /// pages containing its spots. Keep a small number of reads in flight.
    pub(super) fn fill_pages(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self.failed || (self.sort.is_none() && self.selected.is_empty()) {
            return;
        }
        let total = self.total.unwrap_or(0);
        for page in 0..total.div_ceil(PAGE_SIZE) {
            if self.in_flight.len() >= 4 {
                break;
            }
            if self.sort.is_some() || Self::page_selected(&self.selected, page) {
                self.request_page(page, generation, cx);
            }
        }
    }

    pub(super) fn page_selected(selected: &BTreeSet<u32>, page: u32) -> bool {
        let first = page * PAGE_SIZE;
        selected.range(first..first.saturating_add(PAGE_SIZE)).next().is_some()
    }

    pub(super) fn item_at_index(&self, index: u32) -> Option<&PItem> {
        let page = index / PAGE_SIZE;
        let offset = (index % PAGE_SIZE) as usize;
        let items = self.pages.get(&page)?;
        items.get(offset)
    }

    pub(super) fn first_covers(&self) -> Vec<Option<CoverId>> {
        let total = self.total.unwrap_or(0).min(4);
        let mut out = Vec::with_capacity(total as usize);
        for index in 0..total {
            out.push(self.item_at_index(index).and_then(|item| item.track.cover));
        }
        out
    }

    fn prepare_order(&mut self, total: u32, sort: PlaylistSort) -> bool {
        if self.sorted.len() == total as usize {
            return true;
        }
        if !(0..total.div_ceil(PAGE_SIZE)).all(|page| self.pages.contains_key(&page)) {
            return false;
        }
        let mut items: Vec<_> = self.pages.values().flatten().take(total as usize).collect();
        sort.order(&mut items);
        self.sorted = items.into_iter().map(|item| item.index).collect();
        self.sorted.len() == total as usize
    }

    pub(super) fn set_sort(&mut self, sort: Option<PlaylistSort>, cx: &mut Context<Self>) {
        if self.sort == sort {
            return;
        }
        self.sort = sort;
        self.sorted.clear();
        self.change_page(0, cx);
        if sort.is_some() {
            let generation = self.generation;
            self.fill_pages(generation, cx);
        }
        cx.notify();
    }

    fn change_page(&mut self, index: usize, cx: &mut Context<Self>) {
        self.page = Pagination::new(index, self.total.unwrap_or(0) as usize).index();
        self.selection.take();
        self.selected.clear();
        self.anchor = None;
        self.focus.clear();
        self.scroll.scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        cx.notify();
    }

    pub(super) fn save_rename(&mut self, cx: &mut Context<Self>) {
        if !self.renaming {
            return;
        }
        let value = self.input.read(cx).value().to_string();
        let name = value.trim().to_string();
        if name.is_empty() {
            cx.notify();
            return;
        }
        self.renaming = false;
        self.ui
            .engine
            .dispatch(Intent::Playlist(PlaylistIntent::Rename { id: self.id, name }));
        cx.notify();
    }

    fn retry(&self, cx: &mut Context<Self>) -> AnyElement {
        empty_state(
            IconName::DangerTriangle,
            t!("playlists.load-failed"),
            t!("playlists.load-help"),
        )
        .action(
            button("playlist-retry", t!("downloads.retry")).on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                view.refresh(cx);
                cx.notify();
            })),
        )
        .into_any_element()
    }

    pub(super) fn manual(&self) -> bool {
        matches!(&self.playlist, Load::Ready(playlist) if playlist.rules.is_none())
    }

    fn list_area(&mut self, total: u32, cx: &mut Context<Self>) -> AnyElement {
        if self.failed {
            return self.retry(cx);
        }
        if total == 0 {
            if !self.manual() {
                return empty_state(
                    IconName::Playlist2,
                    t!("playlists.smart-empty-title"),
                    t!("playlists.smart-empty-help"),
                )
                .into_any_element();
            }
            let nav = self.ui.nav.clone();
            let action = button("playlist-find-songs", t!("playlists.empty-action"))
                .primary()
                .on_click(move |_: &ClickEvent, _, cx| {
                    nav.go(
                        Route {
                            kind: RouteKind::Search,
                            id: None,
                            text: None,
                        },
                        cx,
                    );
                });
            let empty = empty_state(
                IconName::Playlist2,
                t!("playlists.empty-title"),
                t!("playlists.empty-help"),
            )
            .action(action);
            return div()
                .id("playlist-empty-drop")
                .size_full()
                .on_drop(
                    cx.listener(|view, drag: &au_ui_kit::track_list::DragTracks, window, cx| {
                        view.drop_tracks(drag, window, cx)
                    }),
                )
                .child(empty)
                .into_any_element();
        }
        if let Some(sort) = self.sort
            && !self.prepare_order(total, sort)
        {
            return rows::loading_rows();
        }
        let pagination = Pagination::new(self.page, total as usize);
        let rows = pagination.range();
        let count = rows.len() + usize::from(rows.end == total as usize && self.manual() && self.sort.is_none());
        let list = uniform_list(
            "playlist-tracks",
            count,
            cx.processor(
                move |view: &mut PlaylistView,
                      range: std::ops::Range<usize>,
                      window: &mut Window,
                      cx: &mut Context<PlaylistView>| {
                    view.render_rows(rows.start + range.start..rows.start + range.end, window, cx)
                },
            ),
        )
        .size_full()
        .track_scroll(&self.scroll);
        pagination.wrap(
            div().size_full().relative().child(list),
            &cx.entity(),
            Self::change_page,
        )
    }
}

impl Render for PlaylistView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let narrow = crate::page::narrow(window);
        let loaded = match &self.playlist {
            Load::Ready(playlist) => Some(playlist.clone()),
            _ => None,
        };
        let body: AnyElement = if let Some(playlist) = loaded {
            let total = self.total.unwrap_or(playlist.track_count);
            let header = self.header(&playlist, narrow, &tokens, cx);
            let mut page = v_flex().size_full().gap(gpui_kit::px(16.)).child(header);
            if playlist.sync == SyncState::Conflict {
                page = page.child(conflict_banner(&self.ui, &playlist, &tokens));
            }
            if let Some(sort) = self.sort {
                let hint = t!("playlists.sorted-hint", by = sort.label().to_string());
                page = page.child(
                    div()
                        .id("playlist-sorted-hint")
                        .test_support()
                        .flex_shrink_0()
                        .text_size(px(12.0))
                        .text_color(tokens.ink_muted)
                        .child(text!(hint)),
                );
            }
            let area = self.list_area(total, cx);
            page = page.child(div().flex_1().min_h_0().w_full().relative().child(area));
            page.into_any_element()
        } else if self.failed {
            self.retry(cx)
        } else if matches!(&self.playlist, Load::Loading) {
            detail_loading()
        } else {
            div()
                .size_full()
                .child(empty_state(
                    IconName::Playlist2,
                    t!("playlists.not-found-title"),
                    t!("playlists.not-found-help"),
                ))
                .into_any_element()
        };
        crate::page::page(window, &tokens).child(body)
    }
}

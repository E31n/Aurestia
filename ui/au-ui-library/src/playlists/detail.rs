//! One playlist: its cover and facts, its conflict banner, then its songs.

use std::collections::{BTreeMap, BTreeSet};

use au_contracts::engine::{Intent, PlaylistIntent, Query, QueryResult};
use au_contracts::ids::{CoverId, PlaylistId};
use au_contracts::model::{Playlist, SyncState};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants as _, IconName, button, empty_state, field_state};
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled, Subscription, Task, TestSupportExt as _, UniformListScrollHandle, Window,
    div, px, text, uniform_list,
};

use crate::tracks::ui::{FocusPool, Load, detail_loading};

use super::common::conflict_banner;
use super::logic::{PItem, PAGE_SIZE, PlaylistSort};
use super::rows;

pub(super) fn open(id: PlaylistId, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let input = field_state(t!("playlists.name-placeholder"), window, cx);
    cx.new(|cx| PlaylistView::new(id, ui, input, cx)).into()
}

pub(super) struct PlaylistView {
    pub(super) ui: UiCx,
    pub(super) id: PlaylistId,
    pub(super) playlist: Load<Playlist>,
    pub(super) revision: u64,
    pub(super) generation: u64,
    pub(super) total: Option<u32>,
    pub(super) pages: BTreeMap<u32, Vec<PItem>>,
    /// Pages of the current library state; the others are shown until their new ones arrive.
    fresh: BTreeSet<u32>,
    pub(super) in_flight: BTreeSet<u32>,
    pub(super) _tasks: BTreeMap<u32, Task<()>>,
    pub(super) _meta_task: Option<Task<()>>,
    pub(super) sort: Option<PlaylistSort>,
    pub(super) selected: BTreeSet<u32>,
    pub(super) anchor: Option<u32>,
    pub(super) focus: FocusPool,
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
            revision,
            generation: 0,
            total: None,
            pages: BTreeMap::new(),
            fresh: BTreeSet::new(),
            in_flight: BTreeSet::new(),
            _tasks: BTreeMap::new(),
            _meta_task: None,
            sort: None,
            selected: BTreeSet::new(),
            anchor: None,
            focus: FocusPool::default(),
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
        view.refresh(cx);
        view
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self._tasks.clear();
        self._meta_task = None;
        self.in_flight.clear();
        self.fresh.clear();
        self.selected.clear();
        self.anchor = None;
        let id = self.id;
        let engine = self.ui.engine.clone();
        self.request_page(0, generation, cx);
        let task = cx.spawn(async move |view, cx| {
            let answer = engine.query(Query::Playlists).await;
            let _ = view.update(cx, move |view, cx| {
                if view.generation != generation {
                    return;
                }
                let found = match answer {
                    Ok(QueryResult::Playlists(list)) => list.into_iter().find(|playlist| playlist.id == id),
                    _ => None,
                };
                match found {
                    Some(playlist) => {
                        let total = playlist.track_count;
                        view.playlist = Load::Ready(playlist);
                        view.total = Some(total);
                        view.selected.clear();
                        view.anchor = None;
                        if total > 0 && view.sort.is_some() {
                            view.request_all_pages(generation, cx);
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
        if self.fresh.contains(&page) || self.in_flight.contains(&page) {
            return;
        }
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
                    view.total = Some(data.total);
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
                    view.fresh.insert(page);
                    view.pages.retain(|page, _| page * PAGE_SIZE < data.total.max(1));
                    if view.sort.is_some() {
                        view.request_all_pages(generation, cx);
                    }
                }
                cx.notify();
            });
        });
        self._tasks.insert(page, task);
    }

    fn request_all_pages(&mut self, generation: u64, cx: &mut Context<Self>) {
        let total = self.total.unwrap_or(0);
        let count = total.div_ceil(PAGE_SIZE);
        for page in 0..count {
            self.request_page(page, generation, cx);
        }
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

    fn all_pages_loaded(&self, total: u32) -> bool {
        let count = total.div_ceil(PAGE_SIZE);
        (0..count).all(|page| self.pages.contains_key(&page))
    }

    fn sorted_items(&self, total: u32) -> Vec<PItem> {
        let mut items: Vec<PItem> = (0..total)
            .filter_map(|index| self.item_at_index(index).cloned())
            .collect();
        if let Some(sort) = self.sort {
            items.sort_by(|a, b| {
                sort.compare(&a.track, &b.track)
                    .then_with(|| a.index.cmp(&b.index))
            });
        }
        items
    }

    pub(super) fn set_sort(&mut self, sort: Option<PlaylistSort>, cx: &mut Context<Self>) {
        if self.sort == sort {
            return;
        }
        self.sort = sort;
        self.selected.clear();
        self.anchor = None;
        if sort.is_some() {
            let generation = self.generation;
            self.request_all_pages(generation, cx);
        }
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

    fn list_area(&mut self, total: u32, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if total == 0 {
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
            return empty_state(
                IconName::Playlist2,
                t!("playlists.empty-title"),
                t!("playlists.empty-help"),
            )
            .action(action)
            .into_any_element();
        }
        if self.sort.is_some() && !self.all_pages_loaded(total) {
            return rows::loading_rows();
        }
        if self.sort.is_some() {
            let items = self.sorted_items(total);
            let count = items.len();
            let list = uniform_list(
                "playlist-tracks",
                count,
                cx.processor(
                    move |view: &mut PlaylistView,
                          range: std::ops::Range<usize>,
                          window: &mut Window,
                          cx: &mut Context<PlaylistView>| view.render_sorted_rows(&items, range, window, cx),
                ),
            )
            .size_full()
            .track_scroll(&self.scroll);
            return div().size_full().relative().child(list).into_any_element();
        }
        let count = total as usize + 1;
        let list = uniform_list(
            "playlist-tracks",
            count,
            cx.processor(
                move |view: &mut PlaylistView,
                      range: std::ops::Range<usize>,
                      window: &mut Window,
                      cx: &mut Context<PlaylistView>| view.render_order_rows(range, window, cx),
            ),
        )
        .size_full()
        .track_scroll(&self.scroll);
        div().size_full().relative().child(list).into_any_element()
    }
}

impl Render for PlaylistView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let narrow = f32::from(window.viewport_size().width) < 560.0;
        let loaded = match &self.playlist {
            Load::Ready(playlist) => Some(playlist.clone()),
            _ => None,
        };
        let body: AnyElement = if let Some(playlist) = loaded {
            let total = self.total.unwrap_or(playlist.track_count);
            self.focus.ensure(total as usize, cx);
            let header = self.header(&playlist, narrow, &tokens, cx);
            let mut page = v_flex().size_full().gap_6().child(header);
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
            let area = self.list_area(total, &tokens, cx);
            page = page.child(div().flex_1().min_h_0().w_full().relative().child(area));
            page.into_any_element()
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
        div()
            .size_full()
            .p_6()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .child(body)
    }
}

//! The queue panel: what plays now, what comes next, and every queue there is.

mod clear;
mod groups;
mod pager;
mod row;
mod rows;
mod song_actions;
mod switcher;
mod tabs;

use crate::tabular;
use groups::{Groups, Tab};
use std::ops::Range;
use std::sync::Arc;

use au_contracts::engine::{Intent, Query, QueueIntent, QueueItem, QueueSlice};
use au_contracts::ids::QueueId;
use au_contracts::nav::RouteKind;
use au_ui_kit::controls::{ContextMenuExt as _, empty_state};
use au_ui_kit::{IconName, Registry, Tokens, UiCx, follow, t};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, Role, ScrollStrategy, StatefulInteractiveElement, Styled, Task, UniformListScrollHandle,
    Window, div, px, uniform_list,
};

const ROW_HEIGHT: f32 = 56.0;

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Queue, |_route, ui, _window, cx| {
        QueueView::new(ui, cx).into()
    });
}

/// The queue panel. It works as a page of its own and fills a side panel.
pub struct QueueView {
    ui: UiCx,
    slice: Arc<QueueSlice>,
    pinned: Option<QueueId>,
    viewed: QueueId,
    pager: pager::QueuePager,
    tab: Tab,
    groups: Groups,
    rows: Vec<rows::Row>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    selected: Option<rows::Selection>,
    menu_target: Option<song_actions::SongActions>,
    optimistic: Option<Optimistic>,
    clear: Option<PendingClear>,
    pending_scroll: Option<usize>,
}

struct Optimistic {
    queue: QueueId,
    slots: Vec<Option<Arc<QueueItem>>>,
    current_ordinal: Option<u32>,
    current_index: Option<u32>,
}

struct PendingClear {
    queue: QueueId,
    base_revision: u64,
    fired: bool,
    task: Option<Task<()>>,
}

impl QueueView {
    /// Builds the panel. Put it on a page of its own or fill a side panel with it.
    pub fn new(ui: UiCx, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self::build(ui, cx))
    }

    fn build(ui: UiCx, cx: &mut Context<Self>) -> Self {
        let slice = ui.engine.slices().queue.borrow().clone();
        let viewed = slice.active;
        let scroll: UniformListScrollHandle = ui.nav.keep("queue-scroll", cx);
        let focus = cx.focus_handle().tab_stop(true);
        let mut pager = pager::QueuePager::new();
        pager.reset(Some(slice.revision), false);
        let mut view = Self {
            ui: ui.clone(),
            slice,
            pinned: None,
            viewed,
            pager,
            tab: Tab::Tracks,
            groups: Groups::default(),
            rows: Vec::new(),
            scroll,
            focus,
            selected: None,
            menu_target: None,
            optimistic: None,
            clear: None,
            pending_scroll: None,
        };
        view.reset_rows();
        let at_top = {
            let handle = view.scroll.0.borrow();
            handle.base_handle.offset().y.as_f32() == 0.0
        };
        if at_top {
            view.pending_scroll = view.open_scroll_target();
        }
        au_ui_kit::follow_when(
            &ui.engine.slices().library,
            cx,
            |before, after| before.revision != after.revision || before.tracks != after.tracks,
            |view: &mut Self, _, _| view.refresh_groups(),
        );
        au_ui_kit::follow_when(
            &ui.engine.slices().settings,
            cx,
            |a, b| a.autoplay() != b.autoplay(),
            |_: &mut Self, _, _| {},
        );
        let queue_slice = ui.engine.slices().queue.clone();
        follow(&queue_slice, cx, |view: &mut Self, slice: Arc<QueueSlice>, cx| {
            view.on_queue(slice, cx);
        });
        view
    }

    fn resolved_viewed(slice: &QueueSlice, pinned: Option<QueueId>) -> QueueId {
        pinned
            .filter(|id| slice.queues.iter().any(|queue| queue.id == *id))
            .unwrap_or(slice.active)
    }

    fn on_queue(&mut self, next: Arc<QueueSlice>, cx: &mut Context<Self>) {
        let old = self.slice.clone();
        if old == next {
            return;
        }
        if let Some(pin) = self.pinned
            && !next.queues.iter().any(|queue| queue.id == pin)
        {
            self.pinned = None;
        }
        if self.pinned == Some(next.active) {
            self.pinned = None;
        }
        let old_viewed = self.viewed;
        let new_viewed = Self::resolved_viewed(&next, self.pinned);
        let was_active = old_viewed == old.active;
        let now_active = new_viewed == next.active;
        self.slice = next.clone();
        self.on_queue_clear(&old, &next);
        if new_viewed != old_viewed
            || was_active != now_active
            || (now_active && (next.revision != old.revision || next.count != old.count))
        {
            self.groups = Groups::default();
        }
        let mut reload = false;
        if new_viewed != old_viewed || was_active != now_active {
            self.viewed = new_viewed;
            self.selected = None;
            self.optimistic = None;
            self.pager
                .reset(if now_active { Some(next.revision) } else { None }, !now_active);
            self.reset_rows();
            self.pending_scroll = self.open_scroll_target();
            reload = true;
        } else if now_active {
            if old.revision != next.revision {
                self.optimistic = None;
                self.pager.set_revision(Some(next.revision), Some(next.count));
                self.rebuild_rows();
                self.sanitize_selection();
                reload = true;
            } else {
                self.pager.set_revision(Some(next.revision), Some(next.count));
                if row_relevant_changed(&old, &next) {
                    if let Some(optimistic) = self.optimistic.as_mut() {
                        let current_ordinal = next.current.as_ref().map(|item| item.ordinal);
                        let current_index = current_ordinal.and_then(|ordinal| {
                            optimistic
                                .slots
                                .iter()
                                .position(|slot| slot.as_ref().is_some_and(|item| item.ordinal == ordinal))
                                .map(|index| index as u32)
                        });
                        optimistic.current_ordinal = current_ordinal;
                        optimistic.current_index = current_index;
                    }
                    self.rebuild_rows();
                    self.sanitize_selection();
                    reload = true;
                }
            }
        } else {
            let old_count = old
                .queues
                .iter()
                .find(|queue| queue.id == old_viewed)
                .map(|queue| queue.count);
            let new_count = next
                .queues
                .iter()
                .find(|queue| queue.id == new_viewed)
                .map(|queue| queue.count);
            if old_count != new_count {
                self.groups = Groups::default();
                self.pager.reset(None, true);
                self.rebuild_rows();
                self.sanitize_selection();
                reload = true;
            }
        }
        if reload {
            self.request_missing(cx);
        }
    }

    fn query_queue(&self) -> Option<QueueId> {
        if self.viewed == self.slice.active {
            None
        } else {
            Some(self.viewed)
        }
    }

    fn request_missing(&mut self, cx: &mut Context<Self>) {
        if self.tab != Tab::Tracks {
            return;
        }
        let pages = self.pager.missing_visible();
        for page in pages {
            self.request_page(page, cx);
        }
    }

    fn request_page(&mut self, page: u32, cx: &mut Context<Self>) {
        let query = Query::Queue {
            queue: self.query_queue(),
            offset: page * pager::PAGE_SIZE,
            limit: pager::PAGE_SIZE,
        };
        let generation = self.pager.next_generation(page);
        let ui = self.ui.clone();
        let task = cx.spawn(async move |view, cx| {
            let answer = ui.engine.query(query).await;
            let Ok(au_contracts::engine::QueryResult::Queue(page_data)) = answer else {
                tracing::debug!("a queue page could not be loaded");
                return;
            };
            let (items, total, revision) = (page_data.items, page_data.total, page_data.revision);
            let _ = view.update(cx, |view, cx| {
                if view.pager.on_answer(page, generation, items, total, revision) {
                    view.on_page_loaded(cx);
                }
            });
        });
        self.pager.attach_task(page, task);
    }

    fn on_page_loaded(&mut self, cx: &mut Context<Self>) {
        if !self.optimistic_active() {
            self.rebuild_rows();
            self.sanitize_selection();
        }
        self.request_missing(cx);
        cx.notify();
    }

    fn optimistic_active(&self) -> bool {
        self.optimistic
            .as_ref()
            .is_some_and(|optimistic| optimistic.queue == self.viewed)
    }

    fn empty_view(&self) -> AnyElement {
        div()
            .id("queue-empty")
            .flex_1()
            .min_h_0()
            .flex()
            .child(empty_state(
                IconName::Playlist,
                t!("queue.empty-title"),
                t!("queue.empty-help"),
            ))
            .into_any_element()
    }
}

impl Drop for QueueView {
    fn drop(&mut self) {
        if let Some(PendingClear {
            queue,
            fired,
            task,
            base_revision,
        }) = self.clear.take()
        {
            drop(task);
            if !fired && self.is_current_revision(queue, base_revision) {
                self.ui.engine.dispatch(Intent::Queue(QueueIntent::Clear { queue }));
            }
        }
    }
}

impl Render for QueueView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let clear_shown = self.clear.as_ref().is_some_and(|clear| clear.queue == self.viewed);
        let mut root = div()
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .text_color(tokens.ink)
            .child(self.render_header(&tokens, cx))
            .child(self.render_switcher(&tokens, cx));
        if self.clear.as_ref().is_some_and(|clear| !clear.fired) {
            root = root.child(self.render_undo_bar(&tokens, cx));
        }
        if clear_shown {
            self.pause_groups();
            return root.child(self.empty_view());
        }
        if self.rows.is_empty() {
            return root.child(self.empty_view());
        }
        if self.tab != Tab::Tracks {
            self.load_groups(cx);
        } else if let Some(target) = self.pending_scroll.take()
            && target < self.rows.len()
        {
            self.scroll.scroll_to_item(target, ScrollStrategy::Top);
        }
        let focused = self.focus.is_focused(window) && window.last_input_was_keyboard();
        let list = if self.tab == Tab::Tracks {
            uniform_list(
                "queue-rows",
                self.rows.len(),
                cx.processor(
                    move |view: &mut QueueView,
                          range: Range<usize>,
                          _window: &mut Window,
                          cx: &mut Context<QueueView>| {
                        view.visible_rows(range.clone(), cx);
                        let tokens = *Tokens::get(cx);
                        let mut items = Vec::with_capacity(range.len());
                        for row_ix in range {
                            items.push(view.render_row(row_ix, &tokens, cx));
                        }
                        items
                    },
                ),
            )
            .size_full()
            .track_scroll(&self.scroll)
            .into_any_element()
        } else {
            self.render_groups(&tokens, cx)
        };
        let mut area = div()
            .id("queue-list-area")
            .key_context("AuTabs")
            .role(Role::List)
            .aria_label(t!("queue.title"))
            .flex_1()
            .min_h_0()
            .mx(px(8.0))
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| view.on_key(event, window, cx)))
            .child(list);
        if focused {
            area = area.border_1().border_color(tokens.focus);
        }
        // Advancing playback can insert a Played header and move the target to a
        // different virtual row. Own the popup on the stable list, not that row.
        let area = if self.tab == Tab::Tracks {
            let owner = cx.weak_entity();
            area.context_menu(move |menu, window, cx| {
                let target = owner.update(cx, |view, _| {
                    view.menu_target.take().or_else(|| {
                        if !window.last_input_was_keyboard() {
                            return None;
                        }
                        let selected = view.selected?.ordinal;
                        view.rows.iter().find_map(|row| match row {
                            rows::Row::Item { item, current, .. } if item.ordinal == selected => {
                                Some(view.song_actions(item, *current))
                            }
                            _ => None,
                        })
                    })
                });
                match target {
                    Ok(Some(actions)) => actions.menu(menu, window, &owner, cx),
                    _ => menu,
                }
            })
            .into_any_element()
        } else {
            area.into_any_element()
        };
        root.child(area).child(self.render_footer(&tokens, cx))
    }
}

fn row_relevant_changed(old: &QueueSlice, next: &QueueSlice) -> bool {
    old.active != next.active
        || old.revision != next.revision
        || old.count != next.count
        || old.place != next.place
        || old.current != next.current
        || old.next != next.next
}

pub(super) fn format_time(ms: u32) -> String {
    if ms == 0 {
        // Some sources only know it when the song plays.
        return "–".to_owned();
    }
    crate::format_time(ms)
}

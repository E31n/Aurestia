//! A header, a skeleton or a song in the queue, and what dragging one does.

use std::sync::Arc;

use au_contracts::engine::{Intent, QueueIntent, QueueItem};
use au_contracts::ids::QueueId;
use au_ui_kit::controls::skeleton;
use au_ui_kit::cover;
use au_ui_kit::{Tokens, t};
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, AppContext as _, ClickEvent, Context, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, Role, ScrollStrategy, StatefulInteractiveElement, Styled, TestSupportExt, Window, div, px,
    text,
};

use super::rows::{Row, Selection};
use super::{QueueView, ROW_HEIGHT, format_time, tabular};

#[derive(Clone, Debug)]
pub(super) struct DragEntry {
    queue: QueueId,
    revision: u64,
    ordinal: u32,
    title: String,
}

struct DragPreview {
    title: String,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        div()
            .max_w(px(260.0))
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .bg(tokens.surface_raised)
            .border_1()
            .border_color(tokens.accent)
            .text_color(tokens.ink)
            .text_size(px(13.0))
            .child(text!(self.title.clone()))
    }
}

impl QueueView {
    pub(super) fn render_row(&self, row_ix: usize, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(row_ix).cloned() else {
            return div().into_any_element();
        };
        match row {
            Row::Header(section) => {
                let label = section.label();
                div()
                    .id(("queue-header", row_ix))
                    .w_full()
                    .h(px(ROW_HEIGHT))
                    .px(px(12.0))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_muted)
                            .child(text!(id = ("queue-header-text", row_ix), label)),
                    )
                    .into_any_element()
            }
            Row::Skeleton { index } => div()
                .id(("queue-skeleton", index))
                .w_full()
                .h(px(ROW_HEIGHT))
                .px(px(12.0))
                .overflow_hidden()
                .flex()
                .items_center()
                .gap_3()
                .child(skeleton(px(40.0), px(40.0)))
                .child(
                    v_flex()
                        .gap_1()
                        .child(skeleton(px(160.0), px(10.0)))
                        .child(skeleton(px(96.0), px(8.0))),
                )
                .into_any_element(),
            Row::Item { item, index, current } => self.item_row(&item, index, current, tokens, cx),
        }
    }

    fn item_row(
        &self,
        item: &Arc<QueueItem>,
        index: u32,
        current: bool,
        tokens: &Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewed = self.viewed;
        let active = viewed == self.slice.active;
        let ordinal = item.ordinal;
        let actions = self.song_actions(item, current);
        let selected = self.selected.is_some_and(|selection| selection.ordinal == ordinal);
        let title = if item.title.trim().is_empty() {
            t!("queue.untitled").to_string()
        } else {
            item.title.clone()
        };
        let artist = if item.artist.trim().is_empty() {
            t!("queue.unknown-artist").to_string()
        } else {
            item.artist.clone()
        };
        let mut label = format!("{title} — {artist}");
        if current {
            label.push_str(" — ");
            label.push_str(&t!("queue.section-now-playing"));
        }
        let role = if active { Role::Button } else { Role::ListItem };
        let mut row = div()
            .id(("queue-item", ordinal))
            .relative()
            .w_full()
            .h(px(ROW_HEIGHT))
            .px(px(12.0))
            .rounded(px(10.0))
            .flex()
            .items_center()
            .gap_2()
            .role(role)
            .aria_label(label)
            .aria_selected(selected);
        if current {
            row = row.bg(tokens.accent_soft_fill());
        }
        if selected {
            row = row.bg(tokens.selection).aria_active_descendant();
        }
        if current {
            row = row.child(
                div()
                    .absolute()
                    .left(px(4.0))
                    .top(px(10.0))
                    .bottom(px(10.0))
                    .w(px(3.0))
                    .rounded(px(2.0))
                    .bg(tokens.accent_fill()),
            );
        }
        let title_colour = if current { tokens.accent_soft_ink } else { tokens.ink };
        row = row
            .child(cover::cover(item.cover, px(40.0)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.0))
                            .font_weight(if current {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(title_colour)
                            .child(text!(id = ("queue-title", ordinal), title.clone())),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(tokens.ink_muted)
                            .child(text!(id = ("queue-artist", ordinal), artist)),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .font_features(tabular())
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(id = ("queue-duration", ordinal), format_time(item.duration_ms))),
            )
            .child(actions.buttons(&title, cx))
            .on_mouse_down(
                gpui_kit::MouseButton::Right,
                cx.listener(move |view, _, window, cx| {
                    view.menu_target = Some(actions);
                    view.selected = Some(Selection { ordinal, index });
                    window.focus(&view.focus, cx);
                    cx.notify();
                }),
            );
        if active {
            let revision = self.slice.revision;
            row = row
                .cursor_pointer()
                .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                    if view.viewed != viewed || view.slice.revision != revision || view.tab != super::Tab::Tracks {
                        return;
                    }
                    view.selected = Some(Selection { ordinal, index });
                    window.focus(&view.focus, cx);
                    view.jump_to(ordinal);
                    cx.notify();
                }))
                .on_drag(
                    DragEntry {
                        queue: viewed,
                        revision,
                        ordinal,
                        title,
                    },
                    move |drag: &DragEntry, _, _, cx| {
                        let title = drag.title.clone();
                        cx.new(move |_| DragPreview { title })
                    },
                )
                .on_drop(cx.listener(move |view, drag: &DragEntry, window, cx| {
                    view.drop_entry(drag, Some(ordinal), window, cx);
                }));
        }
        let row = row.test_support();
        if active && !current && !selected {
            let row = row.active(|style| style.bg(tokens.press));
            au_ui_kit::controls::hover_background(row, tokens.hover).into_any_element()
        } else {
            row.into_any_element()
        }
    }

    pub(super) fn drop_entry(
        &mut self,
        drag: &DragEntry,
        before: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_entry(drag.queue, drag.revision, drag.ordinal, before, window, cx);
    }

    pub(super) fn move_entry(
        &mut self,
        queue: QueueId,
        revision: u64,
        ordinal: u32,
        before: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if queue != self.viewed
            || self.viewed != self.slice.active
            || self.tab != super::Tab::Tracks
            || self.clear.is_some()
            || revision != self.slice.revision
            || !self.is_current_revision(queue, revision)
            || before == Some(ordinal)
        {
            return;
        }
        let mut slots: Vec<Option<Arc<QueueItem>>> = self
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::Header(_) => None,
                Row::Item { item, .. } => Some(Some(item.clone())),
                Row::Skeleton { .. } => Some(None),
            })
            .collect();
        let Some(source) = slots
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|item| item.ordinal == ordinal))
        else {
            return;
        };
        let Some(moved) = slots.remove(source) else {
            return;
        };
        let insert_at = match before {
            Some(target) => {
                let Some(position) = slots
                    .iter()
                    .position(|slot| slot.as_ref().is_some_and(|item| item.ordinal == target))
                else {
                    return;
                };
                position
            }
            None => slots.len(),
        };
        if insert_at != source {
            slots.insert(insert_at, Some(moved));
            let current_ordinal = self.slice.current.as_ref().map(|item| item.ordinal);
            let current_index = current_ordinal.and_then(|ordinal| {
                slots
                    .iter()
                    .position(|slot| slot.as_ref().is_some_and(|item| item.ordinal == ordinal))
                    .map(|index| index as u32)
            });
            self.optimistic = Some(super::Optimistic {
                queue: self.viewed,
                slots,
                current_ordinal,
                current_index,
            });
            self.rebuild_rows();
            self.selected = Some(Selection {
                ordinal,
                index: insert_at as u32,
            });
            window.focus(&self.focus, cx);
            if let Some(row) = self
                .rows
                .iter()
                .position(|row| row.item_index() == Some(insert_at as u32))
            {
                self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            }
        }
        self.ui
            .engine
            .dispatch(Intent::Queue(QueueIntent::Move { queue, ordinal, before }));
        cx.notify();
    }

    pub(super) fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let key = event.keystroke.key.as_str();
        if self.tab_key(key, event.is_held, window, cx) {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.tab != super::Tab::Tracks {
            return;
        }
        match key {
            "up" | "down" => {
                let mut songs = self.rows.iter().enumerate().filter_map(|(row, entry)| match entry {
                    Row::Item { item, index, .. } => Some((
                        row,
                        Selection {
                            ordinal: item.ordinal,
                            index: *index,
                        },
                    )),
                    _ => None,
                });
                let current = self
                    .selected
                    .and_then(|selected| songs.clone().find(|&(_, song)| song.ordinal == selected.ordinal));
                let next = match (key, current) {
                    ("up", Some((at, _))) => songs.rfind(|&(row, _)| row < at),
                    ("down", Some((at, _))) => songs.find(|&(row, _)| row > at),
                    ("up", None) => songs.next_back(),
                    _ => songs.next(),
                };
                let Some(next) = next.or(current) else { return };
                self.selected = Some(next.1);
                self.scroll.scroll_to_item(next.0, ScrollStrategy::Nearest);
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }
            "enter" | "space" if !event.is_held => {
                if let Some(selection) = self.selected
                    && self
                        .rows
                        .iter()
                        .any(|row| matches!(row, Row::Item { item, .. } if item.ordinal == selection.ordinal))
                {
                    self.jump_to(selection.ordinal);
                }
                window.prevent_default();
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    pub(super) fn jump_to(&self, ordinal: u32) {
        if self.viewed == self.slice.active
            && self.clear.is_none()
            && self.is_current_revision(self.viewed, self.slice.revision)
        {
            self.ui.engine.dispatch(Intent::Queue(QueueIntent::JumpTo {
                queue: self.viewed,
                ordinal,
            }));
        }
    }
}

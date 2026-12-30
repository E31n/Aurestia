//! Buttons and context menus act on the same occurrence, even when a song is queued twice.
use au_contracts::engine::{Intent, PlayTarget, QueueIntent, QueueItem, QueueSlice};
use au_contracts::ids::{QueueId, TrackId};
use au_ui_kit::controls::{Disableable as _, IconName, PopupMenu, icon_button, menu_item, popup_menu};
use au_ui_kit::t;
use gpui_kit::{
    ClickEvent, Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    WeakEntity, Window, div,
};

use super::{QueueView, Tab};

#[derive(Clone, Copy)]
pub(super) struct SongActions {
    queue: QueueId,
    active: QueueId,
    revision: u64,
    ordinal: u32,
    track: TrackId,
    show_next: bool,
    already_next: bool,
    disabled: bool,
}

#[derive(Clone, Copy)]
enum Action {
    Play,
    PlayNext,
    Remove,
}

#[derive(PartialEq)]
enum Next {
    Before(u32),
    End,
    Loading,
}

impl QueueView {
    // A drag changes the displayed order before the engine publishes its revision.
    // A missing page after the current song must not turn a move into an append.
    fn next_slot(&self, slice: &QueueSlice) -> Next {
        let Some(order) = &self.optimistic else {
            return slice.next.first().map_or(Next::End, |item| Next::Before(item.ordinal));
        };
        let current = slice.current.as_ref().map(|item| item.ordinal);
        let index = match current {
            None => 0,
            Some(_) if current != order.current_ordinal => return Next::Loading,
            Some(_) => match order.current_index {
                Some(index) => index as usize + 1,
                None => return Next::Loading,
            },
        };
        match order.slots.get(index) {
            Some(Some(item)) => Next::Before(item.ordinal),
            Some(None) => Next::Loading,
            None => Next::End,
        }
    }

    pub(super) fn song_actions(&self, item: &QueueItem, current: bool) -> SongActions {
        let active = self.viewed == self.slice.active;
        let next = self.next_slot(&self.slice);
        SongActions {
            queue: self.viewed,
            active: self.slice.active,
            revision: self.slice.revision,
            ordinal: item.ordinal,
            track: item.track,
            show_next: !current || !active,
            already_next: active && next == Next::Before(item.ordinal),
            disabled: self.clear.is_some() || (active && next == Next::Loading),
        }
    }
}

impl SongActions {
    fn run(self, view: &QueueView, action: Action) {
        if view.viewed != self.queue || view.tab != Tab::Tracks || view.clear.is_some() {
            return;
        }
        let latest = view.ui.engine.slices().queue.borrow().clone();
        if latest.active != self.active || latest.revision != self.revision {
            return;
        }
        let queue = self.queue;
        let ordinal = self.ordinal;
        let intent = match action {
            Action::PlayNext if queue != self.active => {
                if !latest.queues.iter().any(|q| q.id == queue) {
                    return;
                }
                QueueIntent::PlayNext {
                    what: PlayTarget::Tracks(vec![self.track]),
                }
            }
            _ if queue != self.active || latest.count == 0 => return,
            Action::Play => QueueIntent::JumpTo { queue, ordinal },
            Action::Remove => QueueIntent::Remove {
                queue,
                ordinals: vec![ordinal],
            },
            Action::PlayNext => {
                // Playback can advance without changing the queue revision while a menu is open.
                if latest.current.as_ref().is_some_and(|now| now.ordinal == ordinal) {
                    return;
                }
                let before = match view.next_slot(&latest) {
                    Next::Before(next) if next != ordinal => Some(next),
                    Next::End => None,
                    _ => return,
                };
                QueueIntent::Move { queue, ordinal, before }
            }
        };
        view.ui.engine.dispatch(Intent::Queue(intent));
    }

    pub(super) fn menu(self, menu: PopupMenu, window: &Window, owner: &WeakEntity<QueueView>) -> PopupMenu {
        let entry = |label, icon, action| {
            let owner = owner.clone();
            menu_item(label, icon, move |_, cx| {
                let _ = owner.update(cx, |view, _| self.run(view, action));
            })
        };
        let mut menu = popup_menu(menu, window);
        if self.queue == self.active {
            menu = menu.item(entry(t!("kit.menu.play"), IconName::Play, Action::Play));
        }
        if self.show_next {
            let label = if self.queue == self.active {
                t!("kit.menu.play-next")
            } else {
                t!("queue.menu-add-next")
            };
            menu = menu.item(
                entry(label, IconName::ListArrowUp, Action::PlayNext).disabled(self.already_next || self.disabled),
            );
        }
        if self.queue == self.active {
            menu = menu.item(entry(t!("queue.menu-remove"), IconName::TrashBinTrash, Action::Remove));
        }
        menu
    }

    pub(super) fn buttons(self, title: &str, cx: &mut Context<QueueView>) -> impl IntoElement + use<> {
        let ordinal = self.ordinal;
        let mut actions = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            // Never drag or activate the row underneath a button, including a disabled one.
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(|event, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                }
            });
        if self.show_next {
            let label = if self.queue != self.active {
                t!("queue.add-next", title = title)
            } else if self.already_next {
                t!("queue.already-next", title = title)
            } else {
                t!("queue.play-next", title = title)
            };
            actions = actions.child(
                icon_button(("queue-play-next", ordinal), IconName::ListArrowUp, label)
                    .disabled(self.already_next || self.disabled)
                    .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        self.run(view, Action::PlayNext);
                    })),
            );
        }
        if self.queue == self.active {
            actions = actions.child(
                icon_button(
                    ("queue-remove", ordinal),
                    IconName::TrashBinTrash,
                    t!("queue.remove-song", title = title),
                )
                .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    self.run(view, Action::Remove);
                })),
            );
        }
        actions
            .id(("queue-actions", ordinal))
            .on_click(|_, _, cx| cx.stop_propagation())
    }
}

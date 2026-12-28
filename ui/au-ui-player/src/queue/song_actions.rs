//! Actions for one occurrence in the queue, independent of row activation and dragging.
use au_contracts::engine::{Intent, PlayTarget, QueueIntent, QueueItem};
use au_ui_kit::controls::{Disableable as _, IconName, icon_button};
use au_ui_kit::t;
use gpui_kit::{
    ClickEvent, Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
};

use super::QueueView;

impl QueueView {
    pub(super) fn song_actions(
        &self,
        item: &QueueItem,
        current: bool,
        title: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let queue = self.viewed;
        let active = self.slice.active;
        let revision = self.slice.revision;
        let ordinal = item.ordinal;
        let track = item.track;
        let mut actions = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            // Buttons live inside a clickable, draggable row. Never start a drag or
            // activate the song underneath a button, including a disabled one.
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(|event, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                }
            });
        if !current || queue != active {
            let already_next = queue == active && self.slice.next.first().is_some_and(|next| next.ordinal == ordinal);
            let label = if queue != active {
                t!("queue.add-next", title = title)
            } else if already_next {
                t!("queue.already-next", title = title)
            } else {
                t!("queue.play-next", title = title)
            };
            actions = actions.child(
                icon_button(("queue-play-next", ordinal), IconName::ListArrowUp, label)
                    .disabled(already_next)
                    .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        if view.viewed != queue || view.tab != super::Tab::Tracks || view.clear.is_some() {
                            return;
                        }
                        let latest = view.ui.engine.slices().queue.borrow().clone();
                        if latest.active != active || latest.revision != revision {
                            return;
                        }
                        let intent = if queue == active {
                            // Move this occurrence, even when the same track occurs twice.
                            // Playback can advance without changing the queue revision.
                            let before = latest.next.first().map(|next| next.ordinal);
                            if before == Some(ordinal)
                                || latest.current.as_ref().is_some_and(|now| now.ordinal == ordinal)
                            {
                                return;
                            }
                            QueueIntent::Move { queue, ordinal, before }
                        } else {
                            QueueIntent::PlayNext {
                                what: PlayTarget::Tracks(vec![track]),
                            }
                        };
                        view.ui.engine.dispatch(Intent::Queue(intent));
                    })),
            );
        }
        if queue == active {
            actions = actions.child(
                icon_button(
                    ("queue-remove", ordinal),
                    IconName::TrashBinTrash,
                    t!("queue.remove-song", title = title),
                )
                .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    if view.viewed == queue
                        && view.tab == super::Tab::Tracks
                        && view.clear.is_none()
                        && view.is_current_revision(queue, revision)
                    {
                        view.ui.engine.dispatch(Intent::Queue(QueueIntent::Remove {
                            queue,
                            ordinals: vec![ordinal],
                        }));
                    }
                })),
            );
        }
        actions
            .id(("queue-actions", ordinal))
            .on_click(|_, _, cx| cx.stop_propagation())
    }
}

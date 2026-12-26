//! Notices as toasts: at most three at once, and errors stay until dismissed.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use au_contracts::engine::{EngineApi, Notice, NoticeLevel};
use au_ui_kit::controls::button;
use au_ui_kit::{Refused, UiCx, strings, t};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::{Context, IntoElement, ParentElement, Styled, Task, WeakEntity, Window, div, text};

use super::shell::Shell;

const MAX_TOASTS: usize = 3;
/// Match the engine's queue when three persistent messages block delivery.
const MAX_WAITING: usize = 16;

#[derive(Default)]
pub(super) struct Toasts {
    waiting: VecDeque<Notice>,
    shown: usize,
}

fn stays(notice: &Notice) -> bool {
    notice.level == NoticeLevel::Error || notice.action.is_some()
}

impl Toasts {
    fn enqueue(&mut self, notice: Notice) {
        if self.waiting.len() == MAX_WAITING {
            if let Some(index) = self.waiting.iter().position(|old| !stays(old)) {
                self.waiting.remove(index);
            } else if stays(&notice) {
                self.waiting.pop_front();
            } else {
                return;
            }
        }
        self.waiting.push_back(notice);
    }
}

pub(super) fn run(engine: Arc<dyn EngineApi>, window: &mut Window, cx: &mut Context<Shell>) -> Task<()> {
    cx.spawn_in(window, async move |shell, cx| {
        loop {
            let notice = engine.next_notice().await;
            let alive = shell
                .update_in(cx, |shell, window, cx| shell.queue_notice(notice, window, cx))
                .is_ok();
            if !alive {
                break;
            }
        }
    })
}

impl Shell {
    pub(super) fn queue_notice(&mut self, notice: Notice, window: &mut Window, cx: &mut Context<Self>) {
        self.toasts.enqueue(notice);
        self.drain_notices(window, cx);
    }

    pub(super) fn drain_notices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while self.toasts.shown < MAX_TOASTS {
            let Some(notice) = self.toasts.waiting.pop_front() else {
                break;
            };
            self.toasts.shown += 1;
            let me = cx.weak_entity();
            push_toast(notice, &self.ui, me, window, cx);
        }
    }

    /// Says why a command was not run.
    pub(super) fn refuse(&mut self, refused: Refused, window: &mut Window, cx: &mut Context<Self>) {
        let key = match refused {
            Refused::Unknown => "shell.command-unknown",
            Refused::NotAllowed => "shell.command-refused",
        };
        self.queue_notice(
            Notice {
                level: NoticeLevel::Warning,
                key: key.to_owned(),
                args: BTreeMap::new(),
                action: None,
            },
            window,
            cx,
        );
    }
}

fn push_toast(notice: Notice, ui: &UiCx, me: WeakEntity<Shell>, window: &mut Window, cx: &mut Context<Shell>) {
    let kind = match notice.level {
        NoticeLevel::Success => NotificationType::Success,
        NoticeLevel::Warning => NotificationType::Warning,
        NoticeLevel::Error => NotificationType::Error,
        _ => NotificationType::Info,
    };
    let message = strings::notice(&notice.key, &notice.args);
    let stays = stays(&notice);
    let mut toast = Notification::new()
        .with_type(kind)
        .autohide(!stays)
        .content(move |_, _, _| div().text_sm().child(text!(message.clone())).into_any_element())
        .on_close(move |window, cx| {
            let _ = me.update(cx, |shell, cx| {
                shell.toasts.shown = shell.toasts.shown.saturating_sub(1);
                shell.drain_notices(window, cx);
            });
        });
    if let Some(intent) = notice.action {
        let engine = ui.engine.clone();
        let label = strings::notice_action(&notice.key).unwrap_or_else(|| t!("shell.undo"));
        toast = toast.action(move |_, _, cx| {
            let engine = engine.clone();
            let intent = intent.clone();
            button("toast-action", label.clone()).on_click(cx.listener(
                move |toast: &mut Notification, _, window, cx| {
                    engine.dispatch(intent.clone());
                    toast.dismiss(window, cx);
                },
            ))
        });
    }
    window.push_notification(toast, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flood_of_updates_does_not_displace_waiting_errors() {
        let mut toasts = Toasts::default();
        let notice = |level| Notice {
            level,
            key: String::new(),
            args: BTreeMap::new(),
            action: None,
        };
        toasts.enqueue(notice(NoticeLevel::Error));
        for _ in 0..MAX_WAITING * 2 {
            toasts.enqueue(notice(NoticeLevel::Info));
        }
        assert_eq!(toasts.waiting.len(), MAX_WAITING);
        assert_eq!(toasts.waiting[0].level, NoticeLevel::Error);
    }
}

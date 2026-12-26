//! Clearing a queue, with eight seconds to take it back. The engine has no undo for a clear, so the clear waits
//! out the offer and only then reaches it.

use std::time::Duration;

use au_contracts::engine::{Intent, QueueIntent, QueueSlice};
use au_contracts::ids::QueueId;
use gpui_kit::Context;

use super::{PendingClear, QueueView};

const CLEAR_UNDO: Duration = Duration::from_secs(8);

impl QueueView {
    pub(super) fn on_queue_clear(&mut self, old: &QueueSlice, next: &QueueSlice) {
        let Some(clear) = self.clear.as_ref() else {
            return;
        };
        let (queue, base_revision, fired) = (clear.queue, clear.base_revision, clear.fired);
        let changed = next.revision != base_revision;
        let emptied = next.count == 0 && old.count != 0;
        if fired {
            if changed || next.active != queue || emptied {
                self.clear = None;
            }
        } else if changed || next.active != queue {
            self.clear = None;
        }
    }

    pub(super) fn begin_clear(&mut self, cx: &mut Context<Self>) {
        if self.clear.is_some()
            || self.viewed != self.slice.active
            || !self.is_current_revision(self.viewed, self.slice.revision)
        {
            return;
        }
        let queue = self.viewed;
        let base_revision = self.slice.revision;
        let task = cx.spawn(async move |view, cx| {
            cx.background_executor().timer(CLEAR_UNDO).await;
            let _ = view.update(cx, |view, cx| view.clear_timeout(queue, cx));
        });
        self.clear = Some(PendingClear {
            queue,
            base_revision,
            fired: false,
            task: Some(task),
        });
        cx.notify();
    }

    // The engine may have published a change that the panel has not rendered yet.
    pub(super) fn is_current_revision(&self, queue: QueueId, revision: u64) -> bool {
        let slices = self.ui.engine.slices();
        let latest = slices.queue.borrow();
        latest.active == queue && latest.revision == revision && latest.count > 0
    }

    fn clear_timeout(&mut self, queue: QueueId, cx: &mut Context<Self>) {
        let Some(clear) = self.clear.as_ref() else {
            return;
        };
        if clear.queue != queue || clear.fired {
            return;
        }
        if self.is_current_revision(queue, clear.base_revision) {
            if let Some(clear) = &mut self.clear {
                clear.fired = true;
            }
            self.ui.engine.dispatch(Intent::Queue(QueueIntent::Clear { queue }));
        } else {
            self.clear = None;
        }
        cx.notify();
    }

    pub(super) fn undo_clear(&mut self, cx: &mut Context<Self>) {
        if self.clear.take().is_some() {
            cx.notify();
        }
    }
}

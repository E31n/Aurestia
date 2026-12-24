//! What the system player asks of the app shell.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Something only the app itself can do. MPRIS sends both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    /// Bring the window to the front.
    Raise,
    /// Close the app.
    Quit,
}

type Handler = Arc<dyn Fn(ShellEvent) + Send + Sync + 'static>;

/// Holds the one handler and keeps events that arrive before it is set.
#[derive(Default)]
pub(crate) struct ShellSink {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    handler: Option<Handler>,
    waiting: VecDeque<ShellEvent>,
}

impl ShellSink {
    /// Installs the handler and hands it everything that waited, oldest first.
    pub(crate) fn set(&self, handler: Handler) {
        let waiting = {
            let mut inner = lock(&self.inner);
            inner.handler = Some(Arc::clone(&handler));
            std::mem::take(&mut inner.waiting)
        };
        for event in waiting {
            handler(event);
        }
    }

    pub(crate) fn emit(&self, event: ShellEvent) {
        let mut inner = lock(&self.inner);
        if let Some(handler) = inner.handler.clone() {
            drop(inner);
            handler(event);
        } else {
            inner.waiting.push_back(event);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

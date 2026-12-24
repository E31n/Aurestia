//! Notices and requests on their way to a screen.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use tokio::sync::Notify;

use super::lock;

/// More than this nobody wants to read afterwards.
const LONGEST: usize = 16;

/// Hands out each thing once, in order, to whoever asks first. What nobody asks for waits; when there is too much of
/// it, the oldest goes.
pub(super) struct Line<T> {
    waiting: Mutex<VecDeque<T>>,
    more: Notify,
}

impl<T> Default for Line<T> {
    fn default() -> Self {
        Self {
            waiting: Mutex::default(),
            more: Notify::new(),
        }
    }
}

impl<T> Line<T> {
    pub fn push(&self, thing: T) {
        let mut waiting = lock(&self.waiting);
        if waiting.len() == LONGEST {
            waiting.pop_front();
        }
        waiting.push_back(thing);
        drop(waiting);
        self.more.notify_one();
    }

    /// Takes something out only in the moment in which it hands it over, so a future that is dropped takes nothing
    /// along. `Notify` passes the call of a dropped one on to the next in line.
    pub async fn next(self: Arc<Self>) -> T {
        loop {
            let more = self.more.notified();
            if let Some(thing) = lock(&self.waiting).pop_front() {
                return thing;
            }
            more.await;
        }
    }
}

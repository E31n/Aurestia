use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use tokio::sync::watch;

use crate::lock;

/// Notices and requests wait here until a screen asks for the next one.
///
/// At most 16 are kept; a seventeenth drops the oldest. A future takes an item only when it is polled and finds one, so
/// dropping a waiting or never-polled future loses nothing.
pub(crate) struct Line<T> {
    capacity: usize,
    items: Mutex<VecDeque<T>>,
    tick: watch::Sender<u64>,
}

impl<T> Line<T> {
    pub(crate) fn new(capacity: usize) -> Arc<Self> {
        let (tick, _) = watch::channel(0);
        Arc::new(Self {
            capacity,
            items: Mutex::new(VecDeque::with_capacity(capacity)),
            tick,
        })
    }

    pub(crate) fn push(&self, item: T) {
        {
            let mut items = lock(&self.items);
            if items.len() >= self.capacity {
                items.pop_front();
            }
            items.push_back(item);
        }
        self.tick.send_modify(|tick| *tick = tick.wrapping_add(1));
    }

    pub(crate) async fn next(self: Arc<Self>) -> T {
        let mut tick = self.tick.subscribe();
        loop {
            tick.borrow_and_update();
            if let Some(item) = { lock(&self.items).pop_front() } {
                return item;
            }
            if tick.changed().await.is_err() {
                // The sender lives in `self`, so a closed channel cannot happen.
                std::future::pending::<()>().await;
            }
        }
    }
}

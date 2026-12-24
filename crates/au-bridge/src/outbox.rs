use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::{Link, lock};

/// Sends whole messages in order without holding a lock while [`Link::send`] runs.
///
/// A link may answer at once from inside `send`, even back into this side. That reentrant call only queues its message;
/// the outer call sends it next. This is also why no caller holds a lock of its own while calling [`Outbox::send`].
pub(crate) struct Outbox {
    link: Arc<dyn Link>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Vec<u8>>,
    draining: bool,
}

impl Outbox {
    pub(crate) fn new(link: Arc<dyn Link>) -> Arc<Self> {
        Arc::new(Self {
            link,
            state: Mutex::new(State::default()),
        })
    }

    pub(crate) fn send(&self, message: Vec<u8>) {
        let mut state = lock(&self.state);
        state.queue.push_back(message);
        if state.draining {
            return;
        }
        state.draining = true;
        loop {
            let Some(next) = state.queue.pop_front() else {
                state.draining = false;
                return;
            };
            drop(state);
            self.link.send(next);
            state = lock(&self.state);
        }
    }
}

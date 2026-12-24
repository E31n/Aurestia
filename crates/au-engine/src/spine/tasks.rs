//! Everything that runs in an engine, and how it ends.

use std::collections::BTreeMap;
use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::pin;
use std::sync::Mutex;
use std::task::Poll;

use au_contracts::rt::TaskHandle;
use tokio::sync::Notify;

use super::lock;
use super::part::Part;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Owner {
    /// Carries out the intents of a domain.
    Domain,
    /// Began in the `start` of this module. The engine waits for it when it stops.
    Listener(Part),
    /// Anything else this module does.
    Worker(Part),
}

/// Holds the handle of every task. So each of them ends with the engine, also one that its module has let go.
#[derive(Default)]
pub(super) struct Tasks {
    running: Mutex<Running>,
    left: Notify,
}

#[derive(Default)]
struct Running {
    closed: bool,
    last_id: u64,
    tasks: BTreeMap<u64, Task>,
}

struct Task {
    owner: Owner,
    /// Missing for a moment while it starts.
    handle: Option<TaskHandle>,
}

// A handle that is dropped ends its task, and what that task holds may end others. So none is dropped under the lock.
impl Tasks {
    /// A place for a task that is about to start. `None`: the engine has stopped.
    pub fn enter(&self, owner: Owner) -> Option<u64> {
        let mut running = lock(&self.running);
        if running.closed {
            return None;
        }
        running.last_id += 1;
        let id = running.last_id;
        running.tasks.insert(id, Task { owner, handle: None });
        Some(id)
    }

    /// The task has started. When it was stopped or came to its end meanwhile, its place is gone, and so the handle
    /// goes too.
    pub fn keep(&self, id: u64, handle: TaskHandle) {
        let mut running = lock(&self.running);
        let late = match running.tasks.get_mut(&id) {
            Some(task) => task.handle.replace(handle),
            None => Some(handle),
        };
        drop(running);
        drop(late);
    }

    /// The task has come to its end.
    pub fn leave(&self, id: u64) {
        let task = lock(&self.running).tasks.remove(&id);
        if let Some(handle) = task.and_then(|task| task.handle) {
            handle.detach();
        }
        self.left.notify_waiters();
    }

    /// Ends the task wherever it is.
    pub fn stop(&self, id: u64) {
        let task = lock(&self.running).tasks.remove(&id);
        drop(task);
        self.left.notify_waiters();
    }

    /// Ends everything this module does.
    pub fn stop_part(&self, part: Part) {
        let mut running = lock(&self.running);
        let (gone, kept): (BTreeMap<u64, Task>, BTreeMap<u64, Task>) = std::mem::take(&mut running.tasks)
            .into_iter()
            .partition(|(_, task)| task.owner == Owner::Listener(part) || task.owner == Owner::Worker(part));
        running.tasks = kept;
        drop(running);
        drop(gone);
        self.left.notify_waiters();
    }

    /// Ends everything, and lets nothing begin any more.
    pub fn close(&self) {
        let mut running = lock(&self.running);
        running.closed = true;
        let gone = std::mem::take(&mut running.tasks);
        drop(running);
        drop(gone);
        self.left.notify_waiters();
    }

    /// Waits until no task of such an owner is left.
    pub async fn ended(&self, owned: impl Fn(Owner) -> bool) {
        loop {
            let left = self.left.notified();
            if !lock(&self.running).tasks.values().any(|task| owned(task.owner)) {
                return;
            }
            left.await;
        }
    }
}

/// Somebody panicked.
pub(super) struct Broke;

/// Runs a task to its end, also when that end is a panic. In the browser a panic ends the whole program instead.
pub(super) async fn caught<T>(task: impl Future<Output = T>) -> Result<T, Broke> {
    let mut task = pin!(task);
    // What the task leaves behind belongs to a module that is switched off, so nobody looks at it again.
    poll_fn(|cx| match catch_unwind(AssertUnwindSafe(|| task.as_mut().poll(cx))) {
        Ok(Poll::Ready(value)) => Poll::Ready(Ok(value)),
        Ok(Poll::Pending) => Poll::Pending,
        Err(_) => Poll::Ready(Err(Broke)),
    })
    .await
}

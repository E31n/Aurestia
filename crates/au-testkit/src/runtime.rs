//! Time that passes only when a test says so.

use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};

use au_contracts::ids::UnixMs;
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};

use crate::lock;

/// When every test begins: 2026-01-01, 00:00 UTC.
pub const START: UnixMs = 1_767_225_600_000;

/// Runs tasks on the thread of the test, in the order in which they were woken.
#[derive(Default)]
pub struct FakeRuntime {
    inner: Arc<Inner>,
}

#[derive(Default)]
struct Inner {
    ready: Arc<Mutex<VecDeque<u64>>>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    now: u64,
    last_id: u64,
    tasks: BTreeMap<u64, Task>,
    /// By time, then by who asked first.
    timers: BTreeMap<(u64, u64), Waker>,
}

struct Task {
    name: &'static str,
    /// `None` while it runs.
    future: Option<BoxFut<'static, ()>>,
}

struct Nudge {
    task: u64,
    ready: Arc<Mutex<VecDeque<u64>>>,
}

impl Wake for Nudge {
    fn wake(self: Arc<Self>) {
        lock(&self.ready).push_back(self.task);
    }
}

/// The future of `block_on` itself.
const TEST: u64 = 0;

impl FakeRuntime {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    /// Lets time pass. Everybody who sleeps wakes at the right moment, one after the other.
    pub fn advance_ms(&self, ms: u64) {
        let until = self.mono_ms() + ms;
        self.run_until_idle();
        while let Some(waker) = self.inner.next_timer(until) {
            waker.wake();
            self.run_until_idle();
        }
        lock(&self.inner.state).now = until;
    }

    /// Runs all tasks until each of them waits for something. No time passes.
    pub fn run_until_idle(&self) {
        without_budget(|| {
            let mut turns = 0;
            while let Some(task) = self.inner.next_ready() {
                self.inner.run(task);
                turns += 1;
                assert!(turns < 1_000_000, "these tasks never rest: {:?}", self.tasks());
            }
        });
    }

    /// Runs `future` to its end, and the tasks along with it. Whenever everybody waits, time jumps to the next moment
    /// somebody waits for.
    pub fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        without_budget(|| self.drive(future))
    }

    fn drive<T>(&self, future: impl Future<Output = T>) -> T {
        let mut future = pin!(future);
        let waker = self.inner.waker(TEST);
        loop {
            if let Poll::Ready(value) = future.as_mut().poll(&mut Context::from_waker(&waker)) {
                return value;
            }
            loop {
                match self.inner.next_ready() {
                    Some(TEST) => break,
                    Some(task) => self.inner.run(task),
                    None => match self.inner.next_timer(u64::MAX) {
                        Some(waker) => waker.wake(),
                        None => panic!("nothing will ever wake this test. Tasks that wait: {:?}", self.tasks()),
                    },
                }
            }
        }
    }

    /// The names of all tasks that are still there, oldest first.
    pub fn tasks(&self) -> Vec<&'static str> {
        lock(&self.inner.state).tasks.values().map(|task| task.name).collect()
    }
}

/// In a `#[tokio::test]` Tokio lets one task do 128 things in a row, then makes it yield and wakes it later. That is
/// after the test has given control back, which it never does in the middle of these loops. So they have no limit.
fn without_budget<T>(work: impl FnOnce() -> T) -> T {
    let work = pin!(tokio::task::unconstrained(async move { work() }));
    match work.poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => unreachable!("it waits for nothing"),
    }
}

impl Inner {
    fn waker(&self, task: u64) -> Waker {
        let ready = self.ready.clone();
        Waker::from(Arc::new(Nudge { task, ready }))
    }

    fn next_ready(&self) -> Option<u64> {
        lock(&self.ready).pop_front()
    }

    /// Moves the clock to the first timer that is due until then.
    fn next_timer(&self, until: u64) -> Option<Waker> {
        let mut state = lock(&self.state);
        let due = state.timers.first_key_value()?.0.0;
        if due > until {
            return None;
        }
        state.now = state.now.max(due);
        state.timers.pop_first().map(|(_, waker)| waker)
    }

    fn run(&self, id: u64) {
        // Woken twice, or stopped meanwhile: nothing to do.
        let future = lock(&self.state).tasks.get_mut(&id).and_then(|task| task.future.take());
        let Some(mut future) = future else { return };
        let done = future
            .as_mut()
            .poll(&mut Context::from_waker(&self.waker(id)))
            .is_ready();
        let mut left = Some(future);
        let mut state = lock(&self.state);
        if done {
            state.tasks.remove(&id);
        } else if let Some(task) = state.tasks.get_mut(&id) {
            task.future = left.take();
        }
        drop(state); // before `left`: a future that ends may stop other tasks
    }
}

impl Runtime for FakeRuntime {
    fn spawn(&self, name: &'static str, task: BoxFut<'static, ()>) -> TaskHandle {
        let id = {
            let mut state = lock(&self.inner.state);
            state.last_id += 1;
            let (id, future) = (state.last_id, Some(task));
            state.tasks.insert(id, Task { name, future });
            id
        };
        lock(&self.inner.ready).push_back(id);
        let inner = Arc::downgrade(&self.inner);
        TaskHandle::new(move || {
            let task = inner.upgrade().and_then(|inner| lock(&inner.state).tasks.remove(&id));
            drop(task);
        })
    }

    fn sleep_ms(&self, ms: u64) -> BoxFut<'static, ()> {
        let due = self.mono_ms().saturating_add(ms);
        let inner = self.inner.clone();
        Box::pin(Sleep {
            inner,
            due,
            timer: None,
        })
    }

    fn unix_ms(&self) -> UnixMs {
        START + self.mono_ms() as UnixMs
    }

    fn mono_ms(&self) -> u64 {
        lock(&self.inner.state).now
    }
}

struct Sleep {
    inner: Arc<Inner>,
    due: u64,
    timer: Option<(u64, u64)>,
}

impl Future for Sleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let inner = self.inner.clone();
        let mut state = lock(&inner.state);
        if state.now >= self.due {
            return Poll::Ready(());
        }
        let timer = self.timer.unwrap_or_else(|| {
            state.last_id += 1;
            (self.due, state.last_id)
        });
        state.timers.insert(timer, cx.waker().clone());
        self.timer = Some(timer);
        Poll::Pending
    }
}

impl Drop for Sleep {
    fn drop(&mut self) {
        if let Some(timer) = self.timer {
            lock(&self.inner.state).timers.remove(&timer);
        }
    }
}

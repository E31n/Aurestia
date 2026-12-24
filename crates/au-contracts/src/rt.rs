//! Time and tasks. The browser has no `Send` futures and no `tokio::time`, so the core only uses this.

use std::future::Future;
use std::pin::Pin;

use crate::ids::UnixMs;

/// A future that can be kept in a box and, except in the browser, sent to another thread.
#[cfg(not(target_family = "wasm"))]
pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
#[cfg(target_family = "wasm")]
pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// `Send`, except in the browser. A real bound, so that `Arc<dyn Trait>` may move between threads.
#[cfg(not(target_family = "wasm"))]
pub trait MaybeSend: Send {}
#[cfg(not(target_family = "wasm"))]
impl<T: Send + ?Sized> MaybeSend for T {}
#[cfg(target_family = "wasm")]
pub trait MaybeSend {}
#[cfg(target_family = "wasm")]
impl<T: ?Sized> MaybeSend for T {}

/// `Sync`, except in the browser.
#[cfg(not(target_family = "wasm"))]
pub trait MaybeSync: Sync {}
#[cfg(not(target_family = "wasm"))]
impl<T: Sync + ?Sized> MaybeSync for T {}
#[cfg(target_family = "wasm")]
pub trait MaybeSync {}
#[cfg(target_family = "wasm")]
impl<T: ?Sized> MaybeSync for T {}

pub trait Runtime: MaybeSend + MaybeSync + 'static {
    /// The task runs until it ends or its handle is dropped.
    #[must_use = "dropping the handle stops the task"]
    fn spawn(&self, name: &'static str, task: BoxFut<'static, ()>) -> TaskHandle;
    fn sleep_ms(&self, ms: u64) -> BoxFut<'static, ()>;
    fn unix_ms(&self) -> UnixMs;
    /// Never jumps, and is the same everywhere in the app: the clock behind every field named `…_mono_ms`.
    fn mono_ms(&self) -> u64;
}

/// Stops its task when it is dropped.
pub struct TaskHandle(Option<Box<dyn Stop>>);

trait Stop: MaybeSend + MaybeSync {
    fn stop(self: Box<Self>);
}

impl<F: FnOnce() + MaybeSend + MaybeSync> Stop for F {
    fn stop(self: Box<Self>) {
        self();
    }
}

impl TaskHandle {
    /// For runtimes: `stop` ends the task.
    pub fn new(stop: impl FnOnce() + MaybeSend + MaybeSync + 'static) -> Self {
        Self(Some(Box::new(stop)))
    }

    /// Lets the task run to its end by itself.
    pub fn detach(mut self) {
        self.0 = None;
    }
}

impl Drop for TaskHandle {
    fn drop(&mut self) {
        if let Some(stop) = self.0.take() {
            stop.stop();
        }
    }
}

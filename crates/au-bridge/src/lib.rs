//! Carries the engine's interface across a border as messages.
//!
//! The browser keeps the engine in a worker and every other platform calls it directly. [`ScreenSide`] pretends
//! to be an [`EngineApi`](au_contracts::engine::EngineApi) and [`EngineSide`] forwards to the real one; the two
//! exchange MessagePack messages through a [`Link`].

mod ack;
mod engine;
mod line;
mod outbox;
mod protocol;
mod screen;
mod slices;

use std::sync::{Mutex, MutexGuard, PoisonError};

pub use self::engine::EngineSide;
pub use self::screen::ScreenSide;

use au_contracts::rt::{MaybeSend, MaybeSync};

/// Where messages leave one side and arrive at the other: `postMessage` in a browser, a queue in tests.
pub trait Link: MaybeSend + MaybeSync {
    fn send(&self, message: Vec<u8>);
}

/// A lock in this crate never guards an invariant that a panic elsewhere should make unusable.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

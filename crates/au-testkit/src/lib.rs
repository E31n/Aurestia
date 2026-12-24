//! Fakes, made-up libraries and test files. For tests only.
//!
//! Every trait of `au-contracts` has a fake here. Fakes write down what they are asked, in order, and never panic: what
//! nobody prepared is `Unsupported`.

mod audio;
pub mod audio_files;
mod engine;
mod files;
mod library;
mod platform;
mod provider;
mod runtime;
#[cfg(not(target_family = "wasm"))]
mod server;
mod small;

use std::sync::{Mutex, MutexGuard, PoisonError};

use au_contracts::error::CoreError;
use au_contracts::rt::BoxFut;

pub use self::audio::{AudioCall, FakeAudio, FakeEars, FakeTap};
pub use self::engine::FakeEngine;
pub use self::files::FakeFiles;
pub use self::library::library;
pub use self::platform::{FakePlatform, FakeSecrets};
pub use self::provider::{FakeProvider, FakeProviders, FakeSink};
pub use self::runtime::{FakeRuntime, START};
#[cfg(not(target_family = "wasm"))]
pub use self::server::{FixtureServer, Recorded, Route};
pub use self::small::{FakeLikes, FakeReadings};

/// Also after a test has panicked elsewhere: a fake holds no promise that could be broken halfway.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An answer that is there already.
fn now<'a, T: Send + 'a>(answer: Result<T, CoreError>) -> BoxFut<'a, Result<T, CoreError>> {
    Box::pin(std::future::ready(answer))
}

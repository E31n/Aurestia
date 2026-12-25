//! What every feature stands on: intents in, slices out, events between the modules.
//!
//! Nobody has to touch this folder to add a feature. Every module has a stub, and `table.rs` calls what is in it:
//!
//! - `start` once, when the engine is built. What it spawns are the listeners of the module.
//! - `handle` for its intents, one after the other within a domain: what takes long belongs into a task. An error
//!   becomes a notice.
//! - `answer` for its questions, each in a task of its own.
//!
//! They all work with an [`EngineCx`]. What a module has to remember is in [`EngineCx::state`], or inside its listener.
//! What it wants to tell the user begins with [`notice`]. A panic switches that module off, and nothing else.
//!
//! All of this is public only for the tests of the modules, which live in `tests/` and see nothing else. There,
//! [`EngineBuilder::build_with`] puts something in the place of single modules.

mod ask;
mod builder;
mod cx;
mod engine;
mod event;
mod inbox;
mod line;
mod log;
mod notices;
mod part;
mod providers;
mod run;
mod slices;
mod system;
mod table;
mod tasks;

use std::sync::{Mutex, MutexGuard, PoisonError};

use au_contracts::error::{CoreError, ErrorCode};
use tokio::sync::watch;

pub use self::ask::Library;
pub use self::builder::{EngineBuilder, Hooks, PluginHost, ProviderFactories, ProviderFactory};
pub use self::cx::EngineCx;
pub use self::engine::Engine;
pub use self::event::Event;
pub use self::notices::notice;
pub use self::part::Part;
pub use self::providers::ProviderSet;
pub use self::run::Hold;
pub use self::slices::{Frames, Publisher, Publishers};
pub use self::table::{Filled, Modules};

/// The answer of a stub.
pub fn unfilled<T>() -> Result<T, CoreError> {
    Err(not_here_yet())
}

/// The user reads that a later version brings it.
fn not_here_yet() -> CoreError {
    CoreError::new(ErrorCode::Unsupported, "not here yet")
}

/// Also after a panic elsewhere: what these locks guard is whole at every moment.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits until a value is as wanted, or until nobody can change it any more.
async fn until<T>(mut value: watch::Receiver<T>, wanted: impl FnMut(&T) -> bool) {
    let _ = value.wait_for(wanted).await;
}

//! What every feature stands on: intents in, slices out, events between the modules.

mod event;
mod inbox;
mod line;
mod log;
mod notices;
mod part;
mod providers;
mod slices;
mod tasks;

use std::sync::{Mutex, MutexGuard, PoisonError};

pub use self::event::Event;
pub use self::notices::notice;
pub use self::part::Part;
pub use self::providers::ProviderSet;
pub use self::slices::{Frames, Publisher, Publishers};

/// Also after a panic elsewhere: what these locks guard is whole at every moment.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

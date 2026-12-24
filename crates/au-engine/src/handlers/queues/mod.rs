//! Several queues.

use au_contracts::engine::QueueIntent;
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// `Switch`, `Create`, `Rename` and `Delete`.
pub(crate) async fn handle(_cx: &EngineCx, _intent: QueueIntent) -> Result<(), CoreError> {
    unfilled()
}

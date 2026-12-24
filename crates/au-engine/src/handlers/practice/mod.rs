//! Loops, sleep timer, trims.

use au_contracts::engine::Intent;
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// `Playback`: `SetLoop`, `Sleep` and `StopAfterCurrent`. `Library`: `SetTrim`.
pub(crate) async fn handle(_cx: &EngineCx, _intent: Intent) -> Result<(), CoreError> {
    unfilled()
}

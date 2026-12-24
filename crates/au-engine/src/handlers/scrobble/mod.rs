//! Logins and telling services what was played.

use au_contracts::engine::SettingsIntent;
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// `Login` and `Logout`.
pub(crate) async fn handle(_cx: &EngineCx, _intent: SettingsIntent) -> Result<(), CoreError> {
    unfilled()
}

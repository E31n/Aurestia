//! Listening together.

use au_contracts::engine::ConnectIntent;
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// `CreateRoom`, `JoinRoom`, `LeaveRoom` and `SetRoom`.
pub(crate) async fn handle(_cx: &EngineCx, _intent: ConnectIntent) -> Result<(), CoreError> {
    unfilled()
}

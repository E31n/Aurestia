//! Playlists.

use au_contracts::engine::PlaylistIntent;
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// All but `SaveSmart`.
pub(crate) async fn handle(_cx: &EngineCx, _intent: PlaylistIntent) -> Result<(), CoreError> {
    unfilled()
}

//! Playing, seeking, sound settings.

use au_contracts::engine::PlaybackIntent;
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

pub(crate) async fn handle(_cx: &EngineCx, _intent: PlaybackIntent) -> Result<(), CoreError> {
    unfilled()
}

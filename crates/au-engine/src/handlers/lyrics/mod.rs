//! Lyrics of the current song.

use au_contracts::engine::LyricsIntent;
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

pub(crate) async fn handle(_cx: &EngineCx, _intent: LyricsIntent) -> Result<(), CoreError> {
    unfilled()
}

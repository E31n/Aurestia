//! Downloads and the playback cache.

use au_contracts::engine::DownloadIntent;
use au_contracts::error::CoreError;
use au_contracts::ids::VersionId;
use au_contracts::provider::StreamSource;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

pub(crate) async fn handle(_cx: &EngineCx, _intent: DownloadIntent) -> Result<(), CoreError> {
    unfilled()
}

/// A download or a copy in the cache. The player asks through `EngineCx::local` before it asks a source. `None`: there
/// is neither.
pub(crate) async fn local(_cx: &EngineCx, _version: VersionId) -> Option<StreamSource> {
    None
}

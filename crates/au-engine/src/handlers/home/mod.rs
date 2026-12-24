//! The lobby: presets, editing, packs, actions.

use au_contracts::engine::{HomeIntent, Query, QueryResult};
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

pub(crate) async fn handle(_cx: &EngineCx, _intent: HomeIntent) -> Result<(), CoreError> {
    unfilled()
}

/// `Query::ArtPreview`, `ExportPack` and `Blob`.
pub(crate) async fn answer(_cx: &EngineCx, _query: Query) -> Result<QueryResult, CoreError> {
    unfilled()
}

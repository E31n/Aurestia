//! Answers to questions of the screens.

pub mod canvas;

use au_contracts::engine::{Query, QueryResult};
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// Every query that no other module answers: `spine/table.rs`.
pub(crate) async fn answer(_cx: &EngineCx, _query: Query) -> Result<QueryResult, CoreError> {
    unfilled()
}

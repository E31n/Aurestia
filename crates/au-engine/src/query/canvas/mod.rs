//! The moving cover of a song.

use au_contracts::engine::{Query, QueryResult};
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

use crate::spine::EngineCx;

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// `Query::Canvas`. As long as nobody looks for clips, no song has one.
pub(crate) async fn answer(_cx: &EngineCx, _query: Query) -> Result<QueryResult, CoreError> {
    Ok(QueryResult::Canvas(None))
}

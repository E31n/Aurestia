//! Adding, testing and scanning sources.

use au_contracts::engine::{Query, QueryResult, SourceIntent};
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

pub(crate) async fn handle(_cx: &EngineCx, _intent: SourceIntent) -> Result<(), CoreError> {
    unfilled()
}

/// `Query::TestSource`, `SearchSource` and `RemoteCover`.
pub(crate) async fn answer(_cx: &EngineCx, _query: Query) -> Result<QueryResult, CoreError> {
    unfilled()
}

//! Equaliser profiles and sound per device.

use au_contracts::engine::{Query, QueryResult, SoundIntent};
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

pub(crate) async fn handle(_cx: &EngineCx, _intent: SoundIntent) -> Result<(), CoreError> {
    unfilled()
}

/// `Query::Headphones`.
pub(crate) async fn answer(_cx: &EngineCx, _query: Query) -> Result<QueryResult, CoreError> {
    unfilled()
}

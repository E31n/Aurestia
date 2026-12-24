//! Connected devices.

use au_contracts::engine::{Intent, Query, QueryResult};
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// `Connect`, except what is for a room. While `ConnectSlice::controlling` names a device, also every `Playback` and
/// `Queue` intent: they are meant for that one. If it no longer does when the turn of such an intent has come, send the
/// intent on its way again with `EngineCx::dispatch`.
pub(crate) async fn handle(_cx: &EngineCx, _intent: Intent) -> Result<(), CoreError> {
    unfilled()
}

/// `Query::Queue` while another device is controlled.
pub(crate) async fn answer(_cx: &EngineCx, _query: Query) -> Result<QueryResult, CoreError> {
    unfilled()
}

//! Mixes, autoplay and smart playlists.

use au_contracts::engine::{MixKind, PlaylistIntent, Query, QueryResult, SmartRules, TrackSort};
use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::rt::TaskHandle;

use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// `SaveSmart`.
pub(crate) async fn handle(_cx: &EngineCx, _intent: PlaylistIntent) -> Result<(), CoreError> {
    unfilled()
}

/// `Query::Mixes`, and `Query::Tracks` with `TrackFilter::Rules`.
pub(crate) async fn answer(_cx: &EngineCx, _query: Query) -> Result<QueryResult, CoreError> {
    unfilled()
}

/// The songs of a mix in playing order. The library asks for `PlayTarget::Mix`, through `EngineCx::mix`.
pub(crate) async fn mix(_cx: &EngineCx, _kind: MixKind) -> Result<Vec<TrackId>, CoreError> {
    unfilled()
}

/// The songs these rules mean. The library asks for smart playlists and lists by rules, through `EngineCx::matching`.
pub(crate) async fn matching(_cx: &EngineCx, _rules: &SmartRules, _sort: TrackSort) -> Result<Vec<TrackId>, CoreError> {
    unfilled()
}

/// What goes on when the queue runs out and autoplay is on. The player asks through `EngineCx::more`, before the last
/// song ends, with everything that was in the queue, the newest last. Nothing: it stops there.
pub(crate) async fn more(_cx: &EngineCx, _heard: &[TrackId]) -> Vec<TrackId> {
    Vec::new()
}

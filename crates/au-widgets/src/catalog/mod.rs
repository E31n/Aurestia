//! Everything a widget can read and do: app data topics, library lists and actions.
//!
//! Values are plain JSON. A topic is rebuilt from the slices it needs; a list asks the library through
//! [`AppData::query`]; an action becomes an [`Intent`](au_contracts::engine::Intent) or a
//! [`UiRequest`](au_contracts::engine::UiRequest).

mod actions;
mod entries;
mod lists;
mod time;
mod topics;

use au_contracts::engine::{Query, QueryResult, Slices, StatsReport};
use au_contracts::error::CoreError;
use au_contracts::home::{ArtRef, ArtState};
use au_contracts::ids::{SourceId, UnixMs};
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync};
use serde_json::Value;

pub use self::actions::{ActionError, Resolved, needs, resolve};
pub use self::entries::catalog;
pub use self::lists::{
    DataFrom, DataPick, DataSort, DataSpec, ITEM_FIELDS, IdRef, LIST_FILTERS, MAX_LIST_LIMIT, list,
};
pub use self::topics::topic;

/// What the widget layer asks of the app.
///
/// The first three methods are the engine boundary itself. The clock and statistics are the engine's too: a widget
/// never reads the system clock and never queries while it is being drawn. The engine overrides all seven; the
/// defaults are only for a fake that has no time and no history.
pub trait AppData: MaybeSend + MaybeSync {
    fn slices(&self) -> &Slices;
    fn query(&self, q: Query) -> BoxFut<'static, Result<QueryResult, CoreError>>;
    /// A picture state for an art reference. Starts loading it when needed.
    fn art(&self, art: &ArtRef) -> ArtState;
    /// The engine's wall clock, milliseconds since 1970.
    fn unix_ms(&self) -> UnixMs {
        0
    }
    /// The engine's monotonic clock, behind every `…_mono_ms` field.
    fn mono_ms(&self) -> u64 {
        0
    }
    /// The local UTC offset at a moment, in minutes.
    fn utc_offset_min(&self, _at: UnixMs) -> i32 {
        0
    }
    /// The all-time statistics, as [`Query::Stats`] with `StatsRange::All` gives them.
    fn stats(&self) -> StatsReport {
        StatsReport::default()
    }
}

/// An id as an argument or a setting carries it: the number, its decimal text, or an object with `id` (as a picker
/// stores it, with its name beside it).
pub(crate) fn json_id(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64().or_else(|| {
            number
                .as_f64()
                .filter(|n| n.is_finite() && n.fract() == 0.0 && *n >= i64::MIN as f64 && *n <= i64::MAX as f64)
                .map(|n| n as i64)
        }),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        Value::Object(fields) => fields.get("id").and_then(json_id),
        _ => None,
    }
}

/// A source id or the name a picker shows.
pub(crate) fn source_id(value: &Value, app: &dyn AppData) -> Option<SourceId> {
    if let Some(id) = json_id(value) {
        return Some(SourceId(id));
    }
    let name = value.as_str()?;
    source_by_name(name, app)
}

pub(crate) fn source_by_name(name: &str, app: &dyn AppData) -> Option<SourceId> {
    let sources = app.slices().sources.borrow();
    sources
        .sources
        .iter()
        .find(|source| source.config.name == name)
        .map(|source| source.config.id)
}

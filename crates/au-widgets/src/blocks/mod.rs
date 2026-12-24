//! Fills app data into a tree of blocks.

mod check;
mod eval;
mod expr;
mod prepared;
mod usage;
mod values;

use std::collections::BTreeSet;

use au_contracts::home::Size;
use au_contracts::json::Problem;
use serde_json::Value;

pub use self::prepared::{Prepared, press_action};
pub use self::values::{Clock, Values};

/// Everything wrong in `view`, `views` and `data` of a manifest at once, each with its JSON path.
pub fn check(manifest: &Value) -> Vec<Problem> {
    check::check(manifest)
}

/// The topics and data lists a manifest reads, so the host knows when to run it again.
pub fn uses(manifest: &Value) -> BTreeSet<String> {
    usage::uses(manifest)
}

/// Evaluates a block manifest with `values` at `size`. Returns the finished tree as JSON (for
/// [`crate::frame::finish`]) and what was cut or unknown.
pub fn evaluate(manifest: &Value, values: &Values, size: Size) -> (Value, Vec<Problem>) {
    Prepared::new(manifest).evaluate(values, size)
}

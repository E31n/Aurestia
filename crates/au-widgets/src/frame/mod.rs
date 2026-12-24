//! The finished tree of a widget, within its limits.

mod parse;

use au_contracts::json::Problem;
use au_contracts::widget::WidgetFrame;
use serde_json::Value;

/// The limits of `07-widgets.md`: blocks per frame, nesting depth, characters of text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Blocks in one frame, root included. The contract says 300.
    pub max_blocks: usize,
    /// Deepest block level, root at 1. The contract says 12.
    pub max_depth: usize,
    /// Characters (Unicode scalars) in one text or label. The contract says 500.
    pub max_text: usize,
    /// Entries one list value can show. Keeps untrusted values bounded.
    pub max_list: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_blocks: 300,
            max_depth: 12,
            max_text: 500,
            max_list: 200,
        }
    }
}

/// Turns a finished tree (from blocks or a script) into a frame. Too many blocks or too deep a tree is cut and named;
/// unknown blocks become empty space and are named. Never fails.
pub fn finish(tree: Value, limits: &Limits) -> (WidgetFrame, Vec<Problem>) {
    parse::finish(tree, limits)
}

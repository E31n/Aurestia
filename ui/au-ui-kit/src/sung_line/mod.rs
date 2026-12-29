//! The line being sung, word by word.

mod breaks;
mod draw;
mod fill;

use au_contracts::lyrics::{Cursor, LyricLine};
use gpui_kit::{AnyElement, App, Global, Hsla, Pixels};

use crate::Registry;

pub use self::breaks::{Unit, is_rtl, units, wrap_rows};
pub use self::fill::{Fill, shares};

pub fn register(_: &mut Registry) {}

/// The desktop shell supplies its dictionary controls to the lyrics view.
/// Other platforms and builds with a bundled reader need no install prompt.
pub struct JapaneseDictionaryPrompt(pub fn(&App) -> Option<AnyElement>);
impl Global for JapaneseDictionaryPrompt {}

/// How a sung line looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SungLook {
    /// Font size of the lyric text.
    pub size: Pixels,
    /// Shape all visible layers with the same face used to measure them.
    pub bold: bool,
    pub italic: bool,
    /// Colour of what is already sung.
    pub active: Hsla,
    /// Colour of what is not sung yet.
    pub idle: Hsla,
    /// Show readings above the characters they belong to.
    pub reading: bool,
    /// Show the romanised line below.
    pub romanized: bool,
    /// Show the translation below.
    pub translation: bool,
    /// Most rows the lyric text takes before the rest is left out. `None` takes as many as needed.
    pub max_lines: Option<usize>,
}

/// One line of lyrics whose words fill as they are sung.
///
/// `now` is the line's own cursor: `now.line` is `Some` while this line is being sung.
/// A page that draws every line clears the cursor for the lines that are not current, so
/// each line is drawn in its own state. A line without words lights up as a whole.
pub fn sung_line(line: &LyricLine, now: Cursor, look: &SungLook) -> AnyElement {
    draw::element(line, now, look, None)
}

pub use draw::{LayerMetrics, longest_line_em};

/// Scale to the longest line of the song using the actual layout width.
pub fn fitted_line(line: &LyricLine, now: Cursor, look: &SungLook, longest_em: f32) -> AnyElement {
    draw::element(line, now, look, Some(longest_em))
}

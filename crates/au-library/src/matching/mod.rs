//! Keys that recognise the same song.

mod features;
mod fold;
mod parse;
mod text;
mod track;

pub use text::{normalize_title, NormalTitle, Qualifier};
pub use track::{key_track, match_key};

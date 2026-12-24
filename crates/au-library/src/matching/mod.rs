//! Keys that recognise the same song.

mod features;
mod fold;
mod parse;
mod text;
mod track;

pub use text::{NormalTitle, Qualifier, normalize_title};
pub use track::{key_track, match_key};

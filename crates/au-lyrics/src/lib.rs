//! Lyrics: formats, timing, looking up, readings, translation.

pub mod detect;
#[cfg(feature = "ja")]
pub mod ja;
pub mod ko;
pub mod lrc;
#[cfg(feature = "finder")]
pub mod lrclib;
pub mod lyricsfile;
#[cfg(feature = "finder")]
pub mod pipeline;
pub mod structured;
pub mod timing;
#[cfg(feature = "finder")]
pub mod translate;
pub mod ttml;
pub mod zh;

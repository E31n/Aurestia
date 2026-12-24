//! Lyrics and their timing. Every byte offset sits on a character boundary.

use serde::{Deserialize, Serialize};

use crate::ids::SourceId;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsDoc {
    pub origin: LyricsOrigin,
    pub sync: SyncLevel,
    pub lang: Option<String>,
    /// Sorted by `start_ms`.
    pub lines: Vec<LyricLine>,
    pub credits: Vec<String>,
}

/// Higher is better.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum SyncLevel {
    None,
    Line,
    Word,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum LyricsOrigin {
    Embedded,
    /// A file next to the song.
    Sidecar,
    Server {
        source: SourceId,
    },
    Lrclib,
    /// Written or pasted by the user.
    User,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub start_ms: u32,
    pub end_ms: u32,
    pub text: String,
    pub words: Vec<LyricWord>,
    pub voice: Voice,
    pub ruby: Vec<Ruby>,
    pub romanized: Option<String>,
    pub translation: Option<String>,
}

/// `from..to` are bytes of the line's `text`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricWord {
    pub start_ms: u32,
    pub end_ms: u32,
    pub from: u32,
    pub to: u32,
}

/// How `from..to` (bytes of the line's `text`) is read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ruby {
    pub from: u32,
    pub to: u32,
    pub reading: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Voice {
    #[default]
    Main,
    Second,
    Background,
}

/// Lyrics as a source delivers them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawLyrics {
    pub format: LyricsFormat,
    pub lang: Option<String>,
    pub body: String,
    pub layer: LyricsLayer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum LyricsFormat {
    Plain,
    Lrc,
    EnhancedLrc,
    Ttml,
    /// The YAML of lrclib.net.
    LyricsFile,
    /// The JSON of OpenSubsonic and Jellyfin.
    Structured,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum LyricsLayer {
    #[default]
    Main,
    Translation,
    Reading,
}

/// One of several lyrics for a song.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsChoice {
    /// Names it for `LyricsIntent::Select`, whatever the order.
    pub key: String,
    pub origin: LyricsOrigin,
    pub sync: SyncLevel,
    pub lang: Option<String>,
    /// Artist and title of a search hit.
    pub found_as: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum LyricsState {
    #[default]
    None,
    Loading,
    Ready,
    NotFound,
    Instrumental,
}

/// What is shown besides the text itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLayers {
    pub reading: bool,
    pub romanized: bool,
    pub translation: bool,
}

impl Default for LyricLayers {
    fn default() -> Self {
        Self {
            reading: true,
            romanized: false,
            translation: false,
        }
    }
}

/// Where the song is in its lyrics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cursor {
    pub line: Option<u32>,
    pub word: Option<u32>,
    /// 0 to 1.
    pub word_progress: f32,
}

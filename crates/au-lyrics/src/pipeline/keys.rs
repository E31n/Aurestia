//! Stable names of choices and where each place ranks.

use au_contracts::lyrics::{LyricsFormat, LyricsOrigin};

/// A short name for log lines and for the identity of a stored row.
pub(super) fn origin_tag(origin: &LyricsOrigin) -> String {
    match origin {
        LyricsOrigin::Embedded => "embedded".to_owned(),
        LyricsOrigin::Sidecar => "sidecar".to_owned(),
        LyricsOrigin::Server { source } => format!("server-{}", source.0),
        LyricsOrigin::Lrclib => "lrclib".to_owned(),
        LyricsOrigin::User => "user".to_owned(),
        _ => "other".to_owned(),
    }
}

fn format_tag(format: LyricsFormat) -> &'static str {
    match format {
        LyricsFormat::Plain => "plain",
        LyricsFormat::Lrc => "lrc",
        LyricsFormat::EnhancedLrc => "enhanced",
        LyricsFormat::Ttml => "ttml",
        LyricsFormat::LyricsFile => "lyricsfile",
        LyricsFormat::Structured => "structured",
        _ => "unknown",
    }
}

/// Names one choice by what it holds, never by its place in a list. `LyricsIntent::Select` keeps working when more
/// results arrive.
pub(super) fn choice_key(origin: &LyricsOrigin, lang: Option<&str>, format: LyricsFormat, body: &str) -> String {
    if matches!(origin, LyricsOrigin::User) {
        return "user".to_owned();
    }
    let mut hash = Fnv::new();
    hash.write(format_tag(format).as_bytes());
    hash.write(&[0]);
    hash.write(lang.unwrap_or("").as_bytes());
    hash.write(&[0]);
    hash.write(body.as_bytes());
    format!(
        "{}:{}:{:016x}",
        origin_tag(origin),
        lang.unwrap_or("-"),
        hash.finish()
    )
}

/// Embedded, then sidecar, then server, then lrclib.
pub(super) fn place_rank(origin: &LyricsOrigin) -> u8 {
    match origin {
        LyricsOrigin::Embedded => 0,
        LyricsOrigin::Sidecar => 1,
        LyricsOrigin::Server { .. } => 2,
        LyricsOrigin::Lrclib => 3,
        LyricsOrigin::User => 0,
        _ => 9,
    }
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

//! Slowed and sped-up versions. People file the lines of the normal song under them, and then nothing fits.

use au_contracts::lyrics::{LyricsDoc, LyricsFormat, LyricsOrigin, SyncLevel};

use super::LyricsPayload;
use super::parse::normalize;
use crate::lrc::parse_lrc;

const MARKS: [&str; 7] = [
    "slowed",
    "sped up",
    "spedup",
    "speed up",
    "nightcore",
    "daycore",
    "slow reverb",
];
/// Two versions whose lengths are closer than this play at the same speed.
const SAME_LENGTH: f64 = 0.04;
/// The last line may begin this much after the end that the file says.
const GRACE_MS: u32 = 1_500;

pub(super) fn is_changed(name: &str) -> bool {
    let name = format!(" {} ", normalize(name));
    MARKS.iter().any(|mark| name.contains(&format!(" {mark} ")))
}

/// The title without its brackets and what follows a dash, where these versions say what they are.
pub(super) fn plain_title(title: &str) -> String {
    let mut out = String::new();
    let mut depth = 0_u32;
    for ch in title.chars() {
        match ch {
            '(' | '[' | '（' | '【' => depth += 1,
            ')' | ']' | '）' | '】' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    if let Some((name, rest)) = out.split_once(" - ")
        && is_changed(rest)
    {
        out = name.to_owned();
    }
    let mut out = out.trim().to_owned();
    for mark in MARKS {
        // Only where nothing separates it: `song slowed`.
        if let Some(name) = out.to_lowercase().strip_suffix(mark)
            && out.is_char_boundary(name.len())
        {
            out.truncate(name.len());
            out = out.trim_end().to_owned();
        }
    }
    out
}

/// Lines that go on after the song has ended belong to a longer version.
pub(super) fn runs_past(doc: &LyricsDoc, duration_ms: u32) -> bool {
    doc.sync != SyncLevel::None
        && duration_ms > 0
        && doc
            .lines
            .last()
            .is_some_and(|line| line.start_ms > duration_ms.saturating_add(GRACE_MS))
}

/// Whether `doc` has the times of `other`, which is a version of another length.
pub(super) fn has_times_of(doc: &LyricsDoc, other: &LyricsDoc) -> bool {
    if doc.sync == SyncLevel::None || other.sync == SyncLevel::None {
        return false;
    }
    let starts = doc.lines.iter().map(|line| line.start_ms);
    let count = starts.len();
    let same = starts
        .filter(|start| other.lines.iter().any(|line| line.start_ms.abs_diff(*start) <= 250))
        .count();
    count >= 4 && same * 5 >= count * 4
}

pub(super) fn other_length(seconds: f64, duration_ms: u32) -> bool {
    let mine = f64::from(duration_ms) / 1000.0;
    mine > 0.0 && (seconds - mine).abs() > mine * SAME_LENGTH
}

/// Only the words are left. Lines at the wrong time are worse than lines without one.
pub(super) fn without_times(payload: LyricsPayload) -> LyricsPayload {
    let lines: Vec<_> = payload.doc.lines.iter().map(|line| line.text.as_str()).collect();
    let body = lines.join("\n");
    let mut doc = parse_lrc(&body);
    doc.origin = LyricsOrigin::Lrclib;
    doc.lang = payload.doc.lang;
    LyricsPayload {
        doc,
        format: LyricsFormat::Plain,
        body,
    }
}

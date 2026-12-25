//! Reading lrclib answers and checking search hits against the song.

use au_contracts::lyrics::{LyricsDoc, LyricsFormat, LyricsOrigin, SyncLevel};
use serde::Deserialize;
use serde_json::Value;

use super::{Lookup, Query};
use crate::lrc::parse_lrc;
use crate::lyricsfile::parse_lyricsfile;

const DURATION_TOLERANCE_MS: f64 = 2_000.0;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Entry {
    #[serde(default)]
    pub(super) track_name: Option<String>,
    #[serde(default)]
    pub(super) artist_name: Option<String>,
    #[serde(default)]
    pub(super) duration: Option<f64>,
    #[serde(default)]
    pub(super) instrumental: Option<bool>,
    #[serde(default)]
    pub(super) plain_lyrics: Option<String>,
    #[serde(default)]
    pub(super) synced_lyrics: Option<String>,
    #[serde(default)]
    pub(super) has_word_sync: Option<bool>,
    #[serde(default)]
    pub(super) lyricsfile: Option<Value>,
}

#[derive(Clone, Debug)]
pub struct LyricsPayload {
    pub doc: LyricsDoc,
    pub format: LyricsFormat,
    pub body: String,
}

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub artist: String,
    pub title: String,
    pub lyrics: Option<LyricsPayload>,
}

/// Turns one lrclib entry into lyrics, choosing the best representation it carries.
pub(super) fn parse_entry(entry: Entry) -> Lookup {
    if entry.instrumental.unwrap_or(false) {
        return Lookup::Instrumental;
    }
    if entry.has_word_sync.unwrap_or(false)
        && let Some(value) = entry.lyricsfile.as_ref().filter(|value| !value.is_null())
    {
        let body = match value {
            Value::String(text) => Some(text.clone()),
            other => serde_json::to_string(other).ok(),
        };
        if let Some(body) = body
            && let Ok(mut doc) = parse_lyricsfile(&body)
            && !doc.lines.is_empty()
        {
            doc.origin = LyricsOrigin::Lrclib;
            return Lookup::Found(LyricsPayload {
                doc,
                format: LyricsFormat::LyricsFile,
                body,
            });
        }
    }
    if let Some(synced) = entry.synced_lyrics.filter(|text| !text.trim().is_empty()) {
        let mut doc = parse_lrc(&synced);
        if !doc.lines.is_empty() {
            let format = if doc.sync == SyncLevel::Word {
                LyricsFormat::EnhancedLrc
            } else {
                LyricsFormat::Lrc
            };
            doc.origin = LyricsOrigin::Lrclib;
            return Lookup::Found(LyricsPayload {
                doc,
                format,
                body: synced,
            });
        }
    }
    if let Some(plain) = entry.plain_lyrics.filter(|text| !text.trim().is_empty()) {
        let mut doc = parse_lrc(&plain);
        if !doc.lines.is_empty() {
            doc.origin = LyricsOrigin::Lrclib;
            return Lookup::Found(LyricsPayload {
                doc,
                format: LyricsFormat::Plain,
                body: plain,
            });
        }
    }
    Lookup::NotFound
}

/// Whether a search hit is the song that was asked for: same title and artist after normalisation, and a duration
/// within two seconds where the length is known.
pub(super) fn matches(entry: &Entry, query: &Query) -> bool {
    let Some(title) = entry.track_name.as_deref() else {
        return false;
    };
    let Some(artist) = entry.artist_name.as_deref() else {
        return false;
    };
    if normalize(title) != normalize(&query.title) || normalize(artist) != normalize(&query.artist) {
        return false;
    }
    if query.duration_ms == 0 {
        return true;
    }
    let Some(duration) = entry.duration else {
        return false;
    };
    let hit_ms = (duration * 1000.0).round();
    let track_ms = f64::from(query.duration_ms);
    (hit_ms - track_ms).abs() <= DURATION_TOLERANCE_MS
}

pub(super) fn search_hit(entry: Entry) -> SearchHit {
    let artist = entry.artist_name.clone().unwrap_or_default();
    let title = entry.track_name.clone().unwrap_or_default();
    let lyrics = match parse_entry(entry) {
        Lookup::Found(payload) => Some(payload),
        Lookup::Instrumental | Lookup::NotFound => None,
    };
    SearchHit { artist, title, lyrics }
}

/// Case, accents of punctuation and runs of spaces do not count.
pub(super) fn normalize(text: &str) -> String {
    let mut words = Vec::new();
    let mut current = String::new();
    for ch in text.to_lowercase().chars() {
        if ch.is_alphanumeric() {
            current.push(ch);
        } else if !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words.join(" ")
}

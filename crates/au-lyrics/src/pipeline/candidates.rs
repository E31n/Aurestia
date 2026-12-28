//! Turning raw lyrics and stored rows into documents that can be ranked and saved.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use au_contracts::ids::{TrackId, UnixMs};
use au_contracts::lyrics::{LyricsDoc, LyricsFormat, LyricsLayer, LyricsOrigin, RawLyrics, SyncLevel};
use au_store::media::{StoredLyrics, WordLine};

use crate::lrc::parse_lrc;
use crate::lrclib::LyricsPayload;
use crate::lyricsfile::parse_lyricsfile;
use crate::structured::from_structured;
use crate::ttml::parse_ttml;

use super::keys::{choice_key, origin_tag, place_rank};

#[derive(Clone, Debug)]
pub(super) struct Candidate {
    pub doc: LyricsDoc,
    pub format: LyricsFormat,
    pub body: String,
    pub key: String,
    pub found_as: Option<String>,
    /// Newly fetched by this find, so the store does not have it yet.
    pub fetched: bool,
}

pub(super) fn is_user(candidate: &Candidate) -> bool {
    candidate.doc.origin == LyricsOrigin::User
}

pub(super) fn from_doc(
    mut doc: LyricsDoc,
    format: LyricsFormat,
    body: String,
    origin: &LyricsOrigin,
    fetched: bool,
) -> Candidate {
    doc.origin = origin.clone();
    let key = choice_key(&doc.origin, doc.lang.as_deref(), format, &body);
    Candidate {
        doc,
        format,
        body,
        key,
        found_as: None,
        fetched,
    }
}

/// Best first: the user's own words, then a higher sync level, then an earlier place.
fn better(left: &Candidate, right: &Candidate) -> Ordering {
    is_user(right)
        .cmp(&is_user(left))
        .then_with(|| right.doc.sync.cmp(&left.doc.sync))
        .then_with(|| place_rank(&left.doc.origin).cmp(&place_rank(&right.doc.origin)))
        .then_with(|| left.key.cmp(&right.key))
}

pub(super) fn is_online(candidate: &Candidate) -> bool {
    matches!(candidate.doc.origin, LyricsOrigin::Server { .. } | LyricsOrigin::Lrclib)
}

pub(super) fn best_auto(candidates: &[Candidate], prefer_online: bool) -> Option<&Candidate> {
    candidates
        .iter()
        .filter(|candidate| !is_user(candidate))
        .min_by(|left, right| {
            (is_online(right) == prefer_online)
                .cmp(&(is_online(left) == prefer_online))
                .then_with(|| better(left, right))
        })
}

/// One choice per stored slot: origin and language. The best document of a slot wins.
pub(super) fn dedupe(mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates.sort_by(better);
    let mut seen: BTreeSet<(String, Option<String>)> = BTreeSet::new();
    candidates.retain(|candidate| seen.insert((origin_tag(&candidate.doc.origin), candidate.doc.lang.clone())));
    candidates
}

/// Reads every main lyric of a place; structured layers are joined by the structured reader.
pub(super) fn docs_from_raw(raws: &[RawLyrics], origin: &LyricsOrigin) -> Vec<Candidate> {
    let aux: Vec<RawLyrics> = raws
        .iter()
        .filter(|raw| raw.format == LyricsFormat::Structured && raw.layer != LyricsLayer::Main)
        .cloned()
        .collect();
    let mut out = Vec::new();
    for raw in raws {
        if raw.layer != LyricsLayer::Main {
            continue;
        }
        if raw.format == LyricsFormat::Structured {
            let mut subset = Vec::with_capacity(1 + aux.len());
            subset.push(raw.clone());
            subset.extend(aux.iter().cloned());
            if let Ok(mut doc) = from_structured(&subset)
                && !doc.lines.is_empty()
            {
                if doc.lang.is_none() {
                    doc.lang = raw.lang.clone();
                }
                out.push(from_doc(doc, LyricsFormat::Structured, raw.body.clone(), origin, true));
            }
        } else if let Some((mut doc, format)) = parse_one(raw)
            && !doc.lines.is_empty()
        {
            if doc.lang.is_none() {
                doc.lang = raw.lang.clone();
            }
            out.push(from_doc(doc, format, raw.body.clone(), origin, true));
        }
    }
    out
}

fn parse_one(raw: &RawLyrics) -> Option<(LyricsDoc, LyricsFormat)> {
    let (doc, format) = match raw.format {
        LyricsFormat::Plain => (parse_lrc(&raw.body), LyricsFormat::Plain),
        LyricsFormat::Lrc => (parse_lrc(&raw.body), LyricsFormat::Lrc),
        LyricsFormat::EnhancedLrc => (parse_lrc(&raw.body), LyricsFormat::EnhancedLrc),
        LyricsFormat::Ttml => (parse_ttml(&raw.body).ok()?, LyricsFormat::Ttml),
        LyricsFormat::LyricsFile => (parse_lyricsfile(&raw.body).ok()?, LyricsFormat::LyricsFile),
        _ => return None,
    };
    Some((doc, format))
}

pub(super) fn is_instrumental_marker(row: &StoredLyrics) -> bool {
    row.origin == LyricsOrigin::Lrclib && row.body.is_empty() && row.lines.is_empty()
}

/// Reads a stored row back into a document. `None` when the stored text can no longer be read.
pub(super) fn candidate_from_stored(row: StoredLyrics) -> Option<Candidate> {
    let format = row.format;
    let body = row.body;
    let lang = row.lang;
    let origin = row.origin;
    let mut doc = match format {
        LyricsFormat::Plain | LyricsFormat::Lrc | LyricsFormat::EnhancedLrc => parse_lrc(&body),
        LyricsFormat::Ttml => parse_ttml(&body).ok()?,
        LyricsFormat::LyricsFile => parse_lyricsfile(&body).ok()?,
        LyricsFormat::Structured => {
            let raw = RawLyrics {
                format: LyricsFormat::Structured,
                lang: lang.clone(),
                body: body.clone(),
                layer: LyricsLayer::Main,
            };
            from_structured(&[raw]).ok()?
        }
        _ => return None,
    };
    if doc.lines.is_empty() {
        return None;
    }
    doc.lang = lang;
    Some(from_doc(doc, format, body, &origin, false))
}

pub(super) fn from_payload(payload: LyricsPayload) -> Option<Candidate> {
    if payload.doc.lines.is_empty() {
        return None;
    }
    Some(from_doc(
        payload.doc,
        payload.format,
        payload.body,
        &LyricsOrigin::Lrclib,
        true,
    ))
}

/// The lines the store keeps for the search: text and start of each line, without a start when there is no sync.
pub(super) fn to_stored(candidate: &Candidate, track: TrackId, now: UnixMs, chosen: bool) -> StoredLyrics {
    let synced = candidate.doc.sync != SyncLevel::None;
    let lines = candidate
        .doc
        .lines
        .iter()
        .map(|line| WordLine {
            start_ms: synced.then_some(line.start_ms),
            text: line.text.clone(),
        })
        .collect();
    StoredLyrics {
        track,
        origin: candidate.doc.origin.clone(),
        lang: candidate.doc.lang.clone(),
        format: candidate.format,
        body: candidate.body.clone(),
        lines,
        chosen,
        offset_ms: 0,
        fetched_at: now,
    }
}

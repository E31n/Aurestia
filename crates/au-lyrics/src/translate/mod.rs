//! Translation is local unless the caller supplies a service for this song.

mod services;

use std::collections::BTreeMap;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, UnixMs};
use au_contracts::lyrics::{LyricsDoc, LyricsOrigin, SyncLevel};
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync};
use au_store::media::{MediaRepo, StoredLyrics};

use crate::detect::{Lang, detect, language};

pub use services::{LibreTranslate, MyMemory};

/// One output per input, in the same order. Only lyric text and language tags cross this boundary.
pub trait Translator: MaybeSend + MaybeSync {
    /// A completed batch is saved before the next one starts.
    fn batch_len(&self, lines: &[String]) -> usize {
        lines.len()
    }

    fn translate<'a>(
        &'a self,
        lines: &'a [String],
        from: Option<&'a str>,
        to: &'a str,
    ) -> BoxFut<'a, Result<Vec<String>, CoreError>>;
}

/// Restore a previously requested translation without consulting any service or searching for alternatives.
/// Keep supplied layers here too, since a stored main document can omit its server's auxiliary layers.
pub async fn restore(
    media: &MediaRepo,
    track: TrackId,
    doc: &mut LyricsDoc,
    to: &str,
    now: UnixMs,
) -> Result<(), CoreError> {
    let slot = cache_slot(doc, to);
    let mut changed = doc.lines.iter().any(|line| !missing(&line.translation));
    if let Some(body) = media.translation(track, slot.clone()).await?
        && let Ok(saved) = serde_json::from_str::<Vec<Option<String>>>(&body)
        && saved.len() == doc.lines.len()
    {
        changed = false;
        for (line, text) in doc.lines.iter_mut().zip(saved) {
            if missing(&line.translation) {
                line.translation = text;
            } else if line.translation != text {
                changed = true;
            }
        }
    }
    if changed {
        save(media, track, &slot, doc, now).await?;
    }
    Ok(())
}

/// Fill gaps without replacing a supplied translation. The caller can keep the updated document
/// even on error. With no permission to send text, pass None and only local sources are consulted.
pub async fn fill(
    media: &MediaRepo,
    track: TrackId,
    doc: &mut LyricsDoc,
    to: &str,
    service: Option<&dyn Translator>,
    now: UnixMs,
) -> Result<(), CoreError> {
    restore(media, track, doc, to, now).await?;
    if doc.lines.iter().all(|line| !missing(&line.translation)) {
        return Ok(());
    }
    let slot = cache_slot(doc, to);
    let target = primary(to);
    let languages = detect(doc);
    let sources: Vec<_> = doc
        .lines
        .iter()
        .zip(languages)
        .map(|(line, detected)| source(detected, doc.lang.as_deref(), &line.text))
        .collect();

    // A second lrclib result must already be here. Searching again would disclose song metadata.
    let mut changed = false;
    for row in media.lyrics(track).await? {
        if row.origin == LyricsOrigin::Lrclib && matches_target(&row, &target) {
            changed |= align(doc, &row);
        }
    }
    let known: BTreeMap<_, _> = doc
        .lines
        .iter()
        .filter(|line| !missing(&line.translation))
        .map(|line| (line.text.trim().to_owned(), line.translation.clone()))
        .collect();
    let mut groups: BTreeMap<Option<String>, Vec<usize>> = BTreeMap::new();
    for (i, (line, from)) in doc.lines.iter_mut().zip(sources).enumerate() {
        if missing(&line.translation) && wanted(&line.text, from.as_deref(), &target) {
            if let Some(translation) = known.get(line.text.trim()) {
                line.translation = translation.clone();
                changed = true;
            } else {
                groups.entry(from).or_default().push(i);
            }
        }
    }
    if changed {
        save(media, track, &slot, doc, now).await?;
    }
    let Some(service) = service else { return Ok(()) };
    for (from, indices) in groups {
        let mut unique = BTreeMap::new();
        let mut lines = Vec::new();
        let mut positions: Vec<Vec<usize>> = Vec::new();
        for i in indices {
            let text = doc.lines[i].text.trim();
            let index = *unique.entry(text).or_insert_with(|| {
                positions.push(Vec::new());
                lines.push(text.to_owned());
                lines.len() - 1
            });
            positions[index].push(i);
        }
        drop(unique);
        let mut start = 0;
        while start < lines.len() {
            let rest = &lines[start..];
            let len = service.batch_len(rest).clamp(1, rest.len());
            let translated = service.translate(&rest[..len], from.as_deref(), to).await?;
            if translated.len() != len || translated.iter().any(|text| text.trim().is_empty()) {
                return Err(invalid_reply());
            }
            for (indices, text) in positions[start..].iter().zip(translated) {
                for &i in indices {
                    doc.lines[i].translation = Some(text.clone());
                }
            }
            save(media, track, &slot, doc, now).await?;
            start += len;
        }
    }
    Ok(())
}

async fn save(media: &MediaRepo, track: TrackId, slot: &str, doc: &LyricsDoc, now: UnixMs) -> Result<(), CoreError> {
    let lines: Vec<_> = doc.lines.iter().map(|line| line.translation.as_deref()).collect();
    let json = serde_json::to_string(&lines)
        .map_err(|_| CoreError::new(ErrorCode::Internal, "could not save translations"))?;
    media.save_translation(track, slot.to_owned(), json, now).await
}

fn cache_slot(doc: &LyricsDoc, to: &str) -> String {
    // Stable FNV-1a over length-delimited UTF-8. Offsets, ruby and timing edits do not invalidate it.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for line in &doc.lines {
        for byte in (line.text.len() as u64)
            .to_le_bytes()
            .into_iter()
            .chain(line.text.bytes())
        {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{}:{hash:016x}", to.to_ascii_lowercase())
}

fn missing(text: &Option<String>) -> bool {
    text.as_deref().is_none_or(|text| text.trim().is_empty())
}

fn primary(tag: &str) -> String {
    let code = tag
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match code.as_str() {
        "jpn" => "ja".into(),
        "zho" | "chi" | "cmn" => "zh".into(),
        "kor" => "ko".into(),
        "eng" => "en".into(),
        _ => code,
    }
}

fn source(detected: Lang, tag: Option<&str>, text: &str) -> Option<String> {
    match detected {
        Lang::Ja => Some("ja".into()),
        Lang::Zh => Some("zh".into()),
        Lang::Ko => Some("ko".into()),
        Lang::Other => {
            let tagged = tag.map(primary).filter(|code| {
                (2..=3).contains(&code.len())
                    && code.bytes().all(|b| b.is_ascii_alphabetic())
                    && !matches!(code.as_str(), "ja" | "zh" | "ko" | "und")
            });
            // Untagged Latin refrains in East Asian lyrics are usually English.
            tagged.or_else(|| {
                let mut letters = text.chars().filter(|c| c.is_alphabetic()).peekable();
                (letters.peek().is_some() && letters.all(|c| c.is_ascii())).then(|| "en".into())
            })
        }
    }
}

fn wanted(text: &str, from: Option<&str>, target: &str) -> bool {
    !matches!(text.trim(), "" | "♪") && from != Some(target)
}

fn matches_target(row: &StoredLyrics, target: &str) -> bool {
    if let Some(lang) = &row.lang {
        return primary(lang) == target;
    }
    let mut found = false;
    for line in &row.lines {
        if let Some(lang) = source(language(&line.text), None, &line.text) {
            if lang != target {
                return false;
            }
            found = true;
        }
    }
    found
}

fn align(doc: &mut LyricsDoc, row: &StoredLyrics) -> bool {
    let mut changed = false;
    let equal_count = doc.lines.len() == row.lines.len();
    let timed: BTreeMap<_, _> = row
        .lines
        .iter()
        .filter_map(|line| Some((line.start_ms?, line)))
        .collect();
    for (i, line) in doc.lines.iter_mut().enumerate() {
        if !missing(&line.translation) || matches!(line.text.trim(), "" | "♪") {
            continue;
        }
        let other = if equal_count {
            row.lines.get(i)
        } else if doc.sync != SyncLevel::None {
            timed.get(&line.start_ms).copied()
        } else {
            None
        };
        if let Some(other) = other
            && !matches!(other.text.trim(), "" | "♪")
            && other.text.trim() != line.text.trim()
        {
            line.translation = Some(other.text.clone());
            changed = true;
        }
    }
    changed
}

fn invalid_reply() -> CoreError {
    CoreError::new(ErrorCode::Corrupt, "the translation service returned incomplete lines")
}

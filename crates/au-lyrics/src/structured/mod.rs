//! Lyrics from servers: the JSON of OpenSubsonic and Jellyfin.

mod jellyfin;
mod json;
mod open;

pub(crate) use json::sanitize_lang;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::lyrics::{
    LyricLine, LyricWord, LyricsDoc, LyricsFormat, LyricsLayer, LyricsOrigin, RawLyrics, SyncLevel, Voice,
};

const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_MISSING_END_MS: u32 = 10_000;
const MATCH_WINDOW_MS: u32 = 2_500;

struct DraftWord {
    start_ms: Option<u32>,
    end_ms: Option<u32>,
    from: usize,
    to: usize,
}

struct DraftLine {
    text: String,
    start_ms: Option<u32>,
    end_ms: Option<u32>,
    words: Vec<DraftWord>,
    voice: Voice,
    translation: Option<String>,
    romanized: Option<String>,
}

struct ParsedLayer {
    layer: LyricsLayer,
    lang: Option<String>,
    lines: Vec<DraftLine>,
}

/// Joins the structured lyrics layers of a server into one document.
///
/// Layers are matched by line index when they have the same line count and by
/// time otherwise. A main layer becomes the document's lines; translation and
/// reading layers fill `translation` and `romanized`.
pub fn from_structured(raws: &[RawLyrics]) -> Result<LyricsDoc, CoreError> {
    let total_bytes = raws
        .iter()
        .filter(|raw| raw.format == LyricsFormat::Structured)
        .fold(0usize, |total, raw| total.saturating_add(raw.body.len()));
    if total_bytes > MAX_INPUT_BYTES {
        return Err(invalid("structured lyrics are too large"));
    }
    let mut layers: Vec<ParsedLayer> = Vec::new();
    let mut saw_structured = false;
    for raw in raws {
        if raw.format != LyricsFormat::Structured {
            continue;
        }
        saw_structured = true;
        layers.extend(json::parse_body(raw)?);
    }
    if !saw_structured || layers.is_empty() {
        return Err(invalid("no structured lyrics"));
    }
    let main_index = layers
        .iter()
        .position(|layer| layer.layer == LyricsLayer::Main && !layer.lines.is_empty())
        .or_else(|| layers.iter().position(|layer| layer.layer == LyricsLayer::Main))
        .unwrap_or_default();
    let main_layer = layers.remove(main_index);
    let lang = main_layer.lang;
    let (mut main_lines, sync) = finalize_lines(main_layer.lines);
    for layer in layers {
        let targets = map_aux_lines(&main_lines, &layer.lines);
        for (aux, target) in layer.lines.iter().zip(targets) {
            let Some(index) = target else {
                continue;
            };
            if aux.text.is_empty() {
                continue;
            }
            match layer.layer {
                LyricsLayer::Translation => {
                    if main_lines[index].translation.is_none() {
                        main_lines[index].translation = Some(aux.text.clone());
                    }
                }
                LyricsLayer::Reading => {
                    if main_lines[index].romanized.is_none() {
                        main_lines[index].romanized = Some(aux.text.clone());
                    }
                }
                _ => {}
            }
        }
    }
    Ok(LyricsDoc {
        origin: LyricsOrigin::Embedded,
        sync,
        lang,
        lines: main_lines,
        credits: Vec::new(),
    })
}

fn map_aux_lines(main: &[LyricLine], aux: &[DraftLine]) -> Vec<Option<usize>> {
    if aux.is_empty() || main.is_empty() {
        return vec![None; aux.len()];
    }
    if aux.len() == main.len() {
        return (0..aux.len()).map(Some).collect();
    }
    if !aux.iter().any(|line| line.start_ms.is_some()) {
        return (0..aux.len())
            .map(|index| (index < main.len()).then_some(index))
            .collect();
    }
    aux.iter().map(|line| match_line(main, line)).collect()
}

fn match_line(main: &[LyricLine], aux: &DraftLine) -> Option<usize> {
    let aux_start = aux.start_ms.unwrap_or(0);
    if aux.start_ms.is_some()
        && let Some(index) = main.iter().position(|line| line.start_ms == aux_start)
    {
        return Some(index);
    }
    let aux_end = aux.end_ms.unwrap_or(aux_start).max(aux_start);
    let mut overlap: Option<(usize, u32)> = None;
    for (index, line) in main.iter().enumerate() {
        let start = aux_start.max(line.start_ms);
        let end = aux_end.min(line.end_ms);
        if end > start {
            let amount = end - start;
            if overlap.is_none_or(|(_, best)| amount > best) {
                overlap = Some((index, amount));
            }
        }
    }
    if let Some((index, _)) = overlap {
        return Some(index);
    }
    let mut nearest: Option<(usize, u32)> = None;
    for (index, line) in main.iter().enumerate() {
        let distance = line.start_ms.abs_diff(aux_start);
        if nearest.is_none_or(|(_, best)| distance < best) {
            nearest = Some((index, distance));
        }
    }
    nearest.and_then(|(index, distance)| (distance <= MATCH_WINDOW_MS).then_some(index))
}

fn finalize_lines(mut drafts: Vec<DraftLine>) -> (Vec<LyricLine>, SyncLevel) {
    let any_timing = drafts
        .iter()
        .any(|line| line.start_ms.is_some() || line.end_ms.is_some() || !line.words.is_empty());
    drafts.sort_by_key(|line| line.start_ms.unwrap_or(0));
    let starts: Vec<u32> = drafts.iter().map(|line| line.start_ms.unwrap_or(0)).collect();
    let mut lines = Vec::with_capacity(drafts.len());
    for (index, draft) in drafts.into_iter().enumerate() {
        let start = starts[index];
        let end = if any_timing {
            match draft.end_ms {
                Some(explicit) => explicit.max(start),
                None => {
                    let cap = start.saturating_add(MAX_MISSING_END_MS);
                    match starts.get(index + 1) {
                        Some(&next) => next.max(start).min(cap),
                        None => cap,
                    }
                }
            }
        } else {
            0
        };
        let text_len = draft.text.len();
        let words = finalize_words(draft.words, text_len, start, end);
        lines.push(LyricLine {
            start_ms: start,
            end_ms: end,
            text: draft.text,
            words,
            voice: draft.voice,
            ruby: Vec::new(),
            romanized: draft.romanized,
            translation: draft.translation,
        });
    }
    let sync = if lines.iter().any(|line| !line.words.is_empty()) {
        SyncLevel::Word
    } else if any_timing {
        SyncLevel::Line
    } else {
        SyncLevel::None
    };
    (lines, sync)
}

fn finalize_words(mut words: Vec<DraftWord>, text_len: usize, start: u32, end: u32) -> Vec<LyricWord> {
    let mut cursor = start;
    for word in &mut words {
        if let Some(word_start) = word.start_ms {
            cursor = cursor.max(word_start);
        } else {
            word.start_ms = Some(cursor);
        }
        if let Some(word_end) = word.end_ms {
            cursor = cursor.max(word_end);
        }
    }
    let mut next_start = end;
    for word in words.iter_mut().rev() {
        if word.end_ms.is_none() {
            word.end_ms = Some(next_start);
        }
        if let Some(word_start) = word.start_ms {
            next_start = word_start;
        }
    }
    words.sort_by_key(|word| word.start_ms.unwrap_or(start));
    let mut previous_start = start;
    let mut finished = Vec::with_capacity(words.len());
    for word in words {
        let from = word.from.min(text_len);
        let to = word.to.min(text_len);
        if from >= to {
            continue;
        }
        let word_start = word.start_ms.unwrap_or(start).clamp(start, end).max(previous_start);
        previous_start = word_start;
        let word_end = word.end_ms.unwrap_or(word_start).max(word_start).min(end);
        finished.push(LyricWord {
            start_ms: word_start,
            end_ms: word_end,
            from: to_u32(from),
            to: to_u32(to),
        });
    }
    finished
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn invalid(message: &'static str) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}

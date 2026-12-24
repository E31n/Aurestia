//! The lyricsfile format of lrclib.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::lyrics::{LyricLine, LyricWord, LyricsDoc, LyricsOrigin, SyncLevel, Voice};
use serde::Deserialize;

const MAX_INPUT_BYTES: usize = 8 * 1024 * 1024;
const MAX_MISSING_END_MS: u32 = 10_000;

#[derive(Deserialize)]
struct Lyricsfile {
    #[serde(default)]
    version: Option<serde_json::Value>,
    #[serde(default)]
    metadata: Option<Metadata>,
    #[serde(default)]
    lines: Option<Vec<RawLine>>,
    #[serde(default)]
    plain: Option<String>,
}

#[derive(Deserialize, Default)]
struct Metadata {
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    instrumental: Option<bool>,
}

#[derive(Deserialize)]
struct RawLine {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    start_ms: Option<i64>,
    #[serde(default)]
    end_ms: Option<i64>,
    #[serde(default)]
    words: Option<Vec<RawWord>>,
}

#[derive(Deserialize)]
struct RawWord {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    start_ms: Option<i64>,
    #[serde(default)]
    end_ms: Option<i64>,
}

struct ParsedWord {
    text: String,
    start_ms: Option<u32>,
    end_ms: Option<u32>,
}

struct DraftLine {
    text: String,
    start_ms: u32,
    end_ms: Option<u32>,
    words: Vec<DraftWord>,
}

struct DraftWord {
    start_ms: Option<u32>,
    end_ms: Option<u32>,
    from: usize,
    to: usize,
}

/// Reads the YAML lyricsfile format of lrclib into a document.
///
/// Version `1.0` is the only accepted version. Missing line and word ends are
/// filled like the contract says, and `plain` is used when no timed lines exist.
pub fn parse_lyricsfile(body: &str) -> Result<LyricsDoc, CoreError> {
    if body.len() > MAX_INPUT_BYTES {
        return Err(invalid("lyricsfile is too large"));
    }
    let options = serde_saphyr::options! {
        budget: serde_saphyr::budget! {
            max_depth: 16,
            max_events: 200_000,
            max_nodes: 50_000,
            max_aliases: 0,
            max_anchors: 0,
            max_merge_keys: 0,
        },
        merge_keys: serde_saphyr::MergeKeyPolicy::Error,
    };
    let document: Lyricsfile =
        serde_saphyr::from_str_with_options(body, options).map_err(|_| invalid("invalid lyricsfile YAML"))?;
    let Some(version) = document.version.as_ref() else {
        return Err(invalid("lyricsfile has no version"));
    };
    if !version_supported(version) {
        return Err(CoreError::new(ErrorCode::Unsupported, "unsupported lyricsfile version"));
    }
    let metadata = document.metadata.unwrap_or_default();
    let lang = sanitize_lang(metadata.language.as_deref());
    if metadata.instrumental.unwrap_or(false) {
        return Ok(plain_document(None, lang));
    }
    let mut drafts = Vec::new();
    if let Some(raw_lines) = document.lines {
        for raw in raw_lines {
            let Some(start) = raw.start_ms else {
                continue;
            };
            let start_ms = clamp_ms(start);
            let end_ms = raw.end_ms.map(clamp_ms);
            let line_text = raw.text.unwrap_or_default();
            let (text, words) = build_words(&line_text, raw.words.unwrap_or_default());
            drafts.push(DraftLine {
                text,
                start_ms,
                end_ms,
                words,
            });
        }
    }
    if drafts.is_empty() {
        return Ok(plain_document(document.plain.as_deref(), lang));
    }
    Ok(timed_document(drafts, lang))
}

fn version_supported(version: &serde_json::Value) -> bool {
    match version {
        serde_json::Value::String(text) => text.trim() == "1.0",
        serde_json::Value::Number(number) => number.as_f64().is_some_and(|value| (value - 1.0).abs() < 1e-9),
        _ => false,
    }
}

fn build_words(line_text: &str, raw_words: Vec<RawWord>) -> (String, Vec<DraftWord>) {
    let words: Vec<ParsedWord> = raw_words
        .into_iter()
        .filter_map(|word| {
            let text = word.text?;
            if text.is_empty() {
                return None;
            }
            Some(ParsedWord {
                text,
                start_ms: word.start_ms.map(clamp_ms),
                end_ms: word.end_ms.map(clamp_ms),
            })
        })
        .collect();
    if words.is_empty() {
        return (line_text.to_owned(), Vec::new());
    }
    let joined: String = words.iter().map(|word| word.text.as_str()).collect();
    let mut ranges = Vec::with_capacity(words.len());
    let mut cursor = 0usize;
    let mut matches = true;
    for word in &words {
        match line_text[cursor..].find(word.text.as_str()) {
            Some(relative) => {
                let from = cursor + relative;
                let to = from + word.text.len();
                ranges.push((from, to));
                cursor = to;
            }
            None => {
                matches = false;
                break;
            }
        }
    }
    let (text, ranges) = if matches && ranges.len() == words.len() {
        (line_text.to_owned(), ranges)
    } else {
        let mut offset = 0usize;
        let ranges = words
            .iter()
            .map(|word| {
                let from = offset;
                offset += word.text.len();
                (from, offset)
            })
            .collect();
        (joined, ranges)
    };
    let words = words
        .into_iter()
        .zip(ranges)
        .map(|(word, (from, to))| DraftWord {
            start_ms: word.start_ms,
            end_ms: word.end_ms,
            from,
            to,
        })
        .collect();
    (text, words)
}

fn plain_document(plain: Option<&str>, lang: Option<String>) -> LyricsDoc {
    let mut lines = Vec::new();
    if let Some(plain) = plain {
        let plain = plain.strip_prefix('\u{feff}').unwrap_or(plain);
        for raw in plain.lines() {
            let text = raw.trim();
            if text.is_empty() {
                continue;
            }
            lines.push(LyricLine {
                start_ms: 0,
                end_ms: 0,
                text: text.to_owned(),
                words: Vec::new(),
                voice: Voice::Main,
                ruby: Vec::new(),
                romanized: None,
                translation: None,
            });
        }
    }
    LyricsDoc {
        origin: LyricsOrigin::Embedded,
        sync: SyncLevel::None,
        lang,
        lines,
        credits: Vec::new(),
    }
}

fn timed_document(mut drafts: Vec<DraftLine>, lang: Option<String>) -> LyricsDoc {
    drafts.sort_by_key(|line| line.start_ms);
    let starts: Vec<u32> = drafts.iter().map(|line| line.start_ms).collect();
    let mut lines = Vec::with_capacity(drafts.len());
    for (index, draft) in drafts.into_iter().enumerate() {
        let start = starts[index];
        let end = match draft.end_ms {
            Some(explicit) => explicit.max(start),
            None => {
                let cap = start.saturating_add(MAX_MISSING_END_MS);
                match starts.get(index + 1) {
                    Some(&next) => next.max(start).min(cap),
                    None => cap,
                }
            }
        };
        let text_len = draft.text.len();
        let words = finalize_words(draft.words, text_len, start, end);
        lines.push(LyricLine {
            start_ms: start,
            end_ms: end,
            text: draft.text,
            words,
            voice: Voice::Main,
            ruby: Vec::new(),
            romanized: None,
            translation: None,
        });
    }
    let sync = if lines.iter().any(|line| !line.words.is_empty()) {
        SyncLevel::Word
    } else {
        SyncLevel::Line
    };
    LyricsDoc {
        origin: LyricsOrigin::Embedded,
        sync,
        lang,
        lines,
        credits: Vec::new(),
    }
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

fn clamp_ms(value: i64) -> u32 {
    u32::try_from(value.max(0)).unwrap_or(u32::MAX)
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn sanitize_lang(lang: Option<&str>) -> Option<String> {
    let lang = lang?.trim();
    if lang.is_empty() || lang.eq_ignore_ascii_case("und") || lang.eq_ignore_ascii_case("xxx") {
        None
    } else {
        Some(lang.to_owned())
    }
}

fn invalid(message: &'static str) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}

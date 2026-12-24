//! Jellyfin structured lyrics. Times are in ticks of 100 nanoseconds.

use au_contracts::error::CoreError;
use au_contracts::lyrics::{LyricsLayer, Voice};
use serde_json::Value;

use super::json::{get, get_array, get_i64, get_str, sanitize_lang};
use super::{DraftLine, DraftWord, ParsedLayer, invalid};

const TICKS_PER_MS: i64 = 10_000;

pub(super) fn parse_tracks(
    dto: &Value,
    tracks: &[Value],
    fallback_layer: LyricsLayer,
    fallback_lang: Option<String>,
) -> Result<Vec<ParsedLayer>, CoreError> {
    let offset = metadata_offset(dto);
    let mut layers = Vec::with_capacity(tracks.len());
    for track in tracks {
        let layer = track_type_layer(get_str(track, "type"), fallback_layer);
        let lang = sanitize_lang(get_str(track, "language")).or_else(|| fallback_lang.clone());
        let lines = parse_track_lines(track, offset)?;
        layers.push(ParsedLayer { layer, lang, lines });
    }
    Ok(layers)
}

pub(super) fn parse_dto(
    dto: &Value,
    fallback_layer: LyricsLayer,
    fallback_lang: Option<String>,
) -> Result<Vec<ParsedLayer>, CoreError> {
    let offset = metadata_offset(dto);
    let Some(lines) = dto.as_object().and_then(|object| get(object, "lyrics")) else {
        return Err(invalid("not structured lyrics"));
    };
    let Some(lines) = lines.as_array() else {
        return Err(invalid("not structured lyrics"));
    };
    Ok(vec![ParsedLayer {
        layer: fallback_layer,
        lang: fallback_lang,
        lines: parse_lines(lines, offset),
    }])
}

pub(super) fn parse_track(
    track: &Value,
    fallback_layer: LyricsLayer,
    fallback_lang: Option<String>,
    offset: i64,
) -> Result<ParsedLayer, CoreError> {
    let layer = track_type_layer(get_str(track, "type"), fallback_layer);
    let lang = sanitize_lang(get_str(track, "language")).or(fallback_lang);
    let lines = parse_track_lines(track, offset)?;
    Ok(ParsedLayer { layer, lang, lines })
}

pub(super) fn metadata_offset(dto: &Value) -> i64 {
    let Some(metadata) = dto.as_object().and_then(|object| get(object, "metadata")) else {
        return 0;
    };
    get_i64(metadata, "offset").map_or(0, ticks_to_offset_ms)
}

pub(super) fn parse_lines(lines: &[Value], offset_ms: i64) -> Vec<DraftLine> {
    lines.iter().map(|line| parse_line(line, offset_ms)).collect()
}

fn parse_track_lines(track: &Value, offset: i64) -> Result<Vec<DraftLine>, CoreError> {
    let Some(lines) = get_array(track, "lines").or_else(|| get_array(track, "lyrics")) else {
        return Err(invalid("not structured lyrics"));
    };
    Ok(parse_lines(lines, offset))
}

fn track_type_layer(kind: Option<&str>, fallback: LyricsLayer) -> LyricsLayer {
    match kind.map(|kind| kind.trim().to_ascii_lowercase()).as_deref() {
        Some("main") => LyricsLayer::Main,
        Some("translation") => LyricsLayer::Translation,
        Some("phonetic") | Some("pronunciation") | Some("romanization") | Some("reading") => LyricsLayer::Reading,
        _ => fallback,
    }
}

fn parse_line(line: &Value, offset_ms: i64) -> DraftLine {
    let mut text = get_str(line, "text").unwrap_or_default().to_owned();
    let start_ticks = get_i64(line, "start");
    let end_ticks = get_i64(line, "end").or_else(|| {
        let duration = get_i64(line, "duration")?;
        Some(start_ticks?.saturating_add(duration))
    });
    let start_ms = start_ticks.map(|ticks| ticks_to_ms_shifted(ticks, offset_ms));
    let end_ms = end_ticks.map(|ticks| ticks_to_ms_shifted(ticks, offset_ms));
    let mut words = Vec::new();
    if let Some(syllables) = get_array(line, "syllables") {
        let (built_text, built_words) = parse_syllables(&text, syllables, offset_ms);
        text = built_text;
        words = built_words;
    } else if let Some(cues) = get_array(line, "cues") {
        words = parse_cues(&text, cues, offset_ms);
    }
    DraftLine {
        text,
        start_ms,
        end_ms,
        words,
        voice: Voice::Main,
        translation: None,
        romanized: None,
    }
}

fn parse_syllables(line_text: &str, syllables: &[Value], offset_ms: i64) -> (String, Vec<DraftWord>) {
    let parsed: Vec<Syllable> = syllables
        .iter()
        .filter_map(|item| {
            let text = get_str(item, "text")?;
            if text.is_empty() {
                return None;
            }
            Some(Syllable {
                text: text.to_owned(),
                start_ms: get_i64(item, "start").map(|ticks| ticks_to_ms_shifted(ticks, offset_ms)),
                end_ms: get_i64(item, "end").map(|ticks| ticks_to_ms_shifted(ticks, offset_ms)),
            })
        })
        .collect();
    if parsed.is_empty() {
        return (line_text.to_owned(), Vec::new());
    }
    let joined: String = parsed.iter().map(|word| word.text.as_str()).collect();
    let mut ranges = Vec::with_capacity(parsed.len());
    let mut cursor = 0usize;
    let mut matches = true;
    for word in &parsed {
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
    let (text, ranges) = if matches && ranges.len() == parsed.len() {
        (line_text.to_owned(), ranges)
    } else {
        let mut offset = 0usize;
        let ranges = parsed
            .iter()
            .map(|word| {
                let from = offset;
                offset += word.text.len();
                (from, offset)
            })
            .collect();
        (joined, ranges)
    };
    let words = parsed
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

struct Syllable {
    text: String,
    start_ms: Option<u32>,
    end_ms: Option<u32>,
}

fn parse_cues(line_text: &str, cues: &[Value], offset_ms: i64) -> Vec<DraftWord> {
    let mut words = Vec::new();
    for cue in cues {
        let start_ms = get_i64(cue, "start").map(|ticks| ticks_to_ms_shifted(ticks, offset_ms));
        let end_ms = get_i64(cue, "end").map(|ticks| ticks_to_ms_shifted(ticks, offset_ms));
        let position = get_i64(cue, "position").and_then(|value| usize::try_from(value).ok());
        let end_position = get_i64(cue, "endPosition").and_then(|value| usize::try_from(value).ok());
        let (Some(position), Some(end_position)) = (position, end_position) else {
            continue;
        };
        let from = utf16_to_byte(line_text, position);
        let to = utf16_to_byte(line_text, end_position);
        if from < to {
            words.push(DraftWord {
                start_ms,
                end_ms,
                from,
                to,
            });
        }
    }
    words
}

fn utf16_to_byte(text: &str, index: usize) -> usize {
    let mut units = 0usize;
    for (byte, character) in text.char_indices() {
        if units >= index {
            return byte;
        }
        units += character.len_utf16();
        if units > index {
            return byte;
        }
    }
    text.len()
}

fn ticks_to_ms_shifted(ticks: i64, offset_ms: i64) -> u32 {
    let raw_ms = ticks / TICKS_PER_MS;
    let shifted = raw_ms.saturating_sub(offset_ms);
    u32::try_from(shifted.max(0)).unwrap_or(u32::MAX)
}

fn ticks_to_offset_ms(ticks: i64) -> i64 {
    ticks / TICKS_PER_MS
}

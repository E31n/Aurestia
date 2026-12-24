//! Shared JSON helpers and the dispatcher for server lyric shapes.

use au_contracts::error::CoreError;
use au_contracts::lyrics::{LyricsLayer, RawLyrics};
use serde_json::Value;

use super::{ParsedLayer, invalid, jellyfin, open};

pub(super) fn parse_body(raw: &RawLyrics) -> Result<Vec<ParsedLayer>, CoreError> {
    let value: Value = serde_json::from_str(&raw.body).map_err(|_| invalid("invalid structured lyrics JSON"))?;
    parse_value(&value, raw.layer, sanitize_lang(raw.lang.as_deref()))
}

fn parse_value(
    value: &Value,
    fallback_layer: LyricsLayer,
    fallback_lang: Option<String>,
) -> Result<Vec<ParsedLayer>, CoreError> {
    match value {
        Value::Array(items) => parse_array(items, fallback_layer, fallback_lang),
        Value::Object(object) => {
            if let Some(response) = get(object, "subsonic-response").or_else(|| get(object, "subsonicResponse")) {
                if let Some(list) = response.as_object().and_then(|response| get(response, "lyricsList")) {
                    return parse_lyrics_list(list, fallback_layer, fallback_lang);
                }
                return Err(invalid("not structured lyrics"));
            }
            if let Some(list) = get(object, "lyricsList") {
                return parse_lyrics_list(list, fallback_layer, fallback_lang);
            }
            if get(object, "line").is_some() || get(object, "cueLine").is_some() {
                return Ok(vec![open::parse_entry(value, fallback_layer, fallback_lang)?]);
            }
            if let Some(tracks) = get(object, "tracks").and_then(Value::as_array)
                && !tracks.is_empty()
            {
                return jellyfin::parse_tracks(value, tracks, fallback_layer, fallback_lang);
            }
            if get(object, "lines").is_some() {
                let offset = jellyfin::metadata_offset(value);
                return Ok(vec![jellyfin::parse_track(
                    value,
                    fallback_layer,
                    fallback_lang,
                    offset,
                )?]);
            }
            if get(object, "lyrics").is_some() || get(object, "metadata").is_some() {
                return jellyfin::parse_dto(value, fallback_layer, fallback_lang);
            }
            Err(invalid("not structured lyrics"))
        }
        _ => Err(invalid("not structured lyrics")),
    }
}

fn parse_array(
    items: &[Value],
    fallback_layer: LyricsLayer,
    fallback_lang: Option<String>,
) -> Result<Vec<ParsedLayer>, CoreError> {
    let looks_open = items
        .first()
        .and_then(Value::as_object)
        .is_some_and(|first| get(first, "line").is_some() || get(first, "cueLine").is_some());
    if looks_open {
        let mut layers = Vec::with_capacity(items.len());
        for item in items {
            layers.push(open::parse_entry(item, fallback_layer, fallback_lang.clone())?);
        }
        return Ok(layers);
    }
    let lines = jellyfin::parse_lines(items, 0);
    if lines.is_empty() {
        return Err(invalid("not structured lyrics"));
    }
    Ok(vec![ParsedLayer {
        layer: fallback_layer,
        lang: fallback_lang,
        lines,
    }])
}

fn parse_lyrics_list(
    list: &Value,
    fallback_layer: LyricsLayer,
    fallback_lang: Option<String>,
) -> Result<Vec<ParsedLayer>, CoreError> {
    let entries = match list {
        Value::Array(_) => list,
        Value::Object(object) => get(object, "structuredLyrics").ok_or_else(|| invalid("not structured lyrics"))?,
        _ => return Err(invalid("not structured lyrics")),
    };
    match entries {
        Value::Array(items) => {
            if items.is_empty() {
                return Err(invalid("not structured lyrics"));
            }
            let mut layers = Vec::with_capacity(items.len());
            for item in items {
                layers.push(open::parse_entry(item, fallback_layer, fallback_lang.clone())?);
            }
            Ok(layers)
        }
        Value::Object(_) => Ok(vec![open::parse_entry(entries, fallback_layer, fallback_lang)?]),
        _ => Err(invalid("not structured lyrics")),
    }
}

pub(super) fn get<'a>(object: &'a serde_json::Map<String, Value>, name: &str) -> Option<&'a Value> {
    if let Some(value) = object.get(name) {
        return Some(value);
    }
    object
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
}

pub(super) fn get_str<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value
        .as_object()
        .and_then(|object| get(object, name))
        .and_then(Value::as_str)
}

pub(super) fn get_array<'a>(value: &'a Value, name: &str) -> Option<&'a [Value]> {
    value
        .as_object()
        .and_then(|object| get(object, name))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
}

pub(super) fn get_i64(value: &Value, name: &str) -> Option<i64> {
    let object = value.as_object()?;
    let raw = get(object, name)?;
    number_i64(raw)
}

pub(super) fn number_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_u64().and_then(|value| i64::try_from(value).ok()))
            .or_else(|| number.as_f64().map(|value| value.round() as i64)),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// `None` also for the codes that mean "nobody knows".
pub(crate) fn sanitize_lang(value: Option<&str>) -> Option<String> {
    let lang = value?.trim();
    if lang.is_empty() || lang.eq_ignore_ascii_case("und") || lang.eq_ignore_ascii_case("xxx") {
        None
    } else {
        Some(lang.to_owned())
    }
}

pub(super) fn inclusive_byte_range(text: &str, byte_start: i64, byte_end: i64) -> Option<(usize, usize)> {
    if byte_start < 0 || byte_end < byte_start {
        return None;
    }
    let length = text.len();
    let start_raw = usize::try_from(byte_start).unwrap_or(usize::MAX).min(length);
    let end_exclusive = byte_end.saturating_add(1);
    let end_raw = usize::try_from(end_exclusive).unwrap_or(usize::MAX).min(length);
    let from = floor_boundary(text, start_raw);
    let to = ceil_boundary(text, end_raw);
    (from < to).then_some((from, to))
}

fn floor_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn ceil_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

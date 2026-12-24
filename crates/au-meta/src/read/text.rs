//! Text cleanup, splitting and value parsing for badly tagged files.

use au_contracts::lyrics::{LyricsFormat, LyricsLayer};

/// Names that really contain a separator we split on.
const PROTECTED_ARTISTS: &[&str] = &[
    "AC/DC",
    "Earth, Wind & Fire",
    "Simon & Garfunkel",
    "Hall & Oates",
    "A;GRUMH...",
];

pub(crate) fn clean_text(text: &str) -> String {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\0' || c == '\u{feff}')
        .to_string()
}

pub(crate) fn latin1_bytes(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        let code = u32::from(c);
        if code > 0xFF {
            return None;
        }
        out.push(u8::try_from(code).ok()?);
    }
    Some(out)
}

/// Repairs UTF-8 bytes that a legacy tag decoded as Latin-1.
pub(crate) fn repair_utf8_mojibake(text: &str) -> Option<String> {
    if !text.chars().any(|c| u32::from(c) >= 0x80) {
        return None;
    }
    let bytes = latin1_bytes(text)?;
    let utf8 = std::str::from_utf8(&bytes).ok()?;
    (utf8 != text).then(|| utf8.to_owned())
}

pub(crate) fn lang_code(lang: &[u8; 3]) -> Option<String> {
    let text = std::str::from_utf8(lang).ok()?;
    let code = clean_text(text).to_ascii_lowercase();
    if code.is_empty() || code == "xxx" || !code.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    Some(code)
}

fn is_protected_artist(name: &str) -> bool {
    PROTECTED_ARTISTS
        .iter()
        .any(|protected| protected.eq_ignore_ascii_case(name.trim()))
}

fn push_unique(out: &mut Vec<String>, value: &str) {
    if !out.iter().any(|existing| existing.eq_ignore_ascii_case(value)) {
        out.push(value.to_string());
    }
}

/// Splits an artist field on `;`, ` / ` and NUL, keeping known names whole.
pub(crate) fn split_artists(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let whole = clean_text(raw);
    if whole.is_empty() {
        return out;
    }
    if is_protected_artist(&whole) {
        out.push(whole);
        return out;
    }
    for chunk in whole.split('\0') {
        let chunk = clean_text(chunk);
        if chunk.is_empty() {
            continue;
        }
        if is_protected_artist(&chunk) {
            push_unique(&mut out, &chunk);
            continue;
        }
        for piece in chunk.split(';') {
            let piece = clean_text(piece);
            if piece.is_empty() {
                continue;
            }
            if is_protected_artist(&piece) {
                push_unique(&mut out, &piece);
                continue;
            }
            for part in piece.split(" / ") {
                let part = clean_text(part);
                if !part.is_empty() {
                    push_unique(&mut out, &part);
                }
            }
        }
    }
    out
}

pub(crate) fn split_genres(values: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for value in values {
        for part in value.split([';', '\0']) {
            let part = clean_text(part);
            if !part.is_empty() {
                push_unique(&mut out, &part);
            }
        }
    }
    out
}

pub(crate) fn parse_number_prefix(text: &str) -> Option<u16> {
    let text = clean_text(text);
    if text.is_empty() {
        return None;
    }
    let first = text.split(['/', '\0', ';']).next()?.trim();
    let digits: String = first.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let value = digits.parse::<u32>().ok()?;
    if value == 0 {
        return None;
    }
    u16::try_from(value).ok()
}

pub(crate) fn parse_year(text: &str) -> Option<u16> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i - start == 4 {
                let run = std::str::from_utf8(&bytes[start..i]).ok()?;
                let year = run.parse::<u16>().ok()?;
                if year >= 1000 {
                    return Some(year);
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

pub(crate) fn parse_db(text: &str) -> Option<f32> {
    let mut s = text.trim();
    let bytes = s.as_bytes();
    if bytes.len() >= 2 {
        let last = bytes[bytes.len() - 1];
        let prev = bytes[bytes.len() - 2];
        if (prev == b'd' || prev == b'D')
            && (last == b'b' || last == b'B')
            && let Some(prefix) = s.get(..s.len() - 2)
        {
            s = prefix.trim();
        }
    }
    let cleaned: String = s
        .chars()
        .map(|c| match c {
            '−' | '–' | '—' => '-',
            ',' => '.',
            _ => c,
        })
        .collect();
    let value = cleaned.trim().parse::<f32>().ok()?;
    value.is_finite().then_some(value)
}

pub(crate) fn parse_peak(text: &str) -> Option<f32> {
    let cleaned: String = text.trim().chars().map(|c| if c == ',' { '.' } else { c }).collect();
    let value = cleaned.parse::<f32>().ok()?;
    (value.is_finite() && value >= 0.0).then_some(value)
}

/// Opus R128 tags are Q7.8 dB relative to -23 LUFS; ReplayGain uses -18 LUFS.
pub(crate) fn parse_r128(text: &str) -> Option<f32> {
    let cleaned = text.trim().replace(',', ".");
    let raw = cleaned.parse::<f32>().ok()?;
    if !raw.is_finite() {
        return None;
    }
    let db = raw / 256.0 + 5.0;
    db.is_finite().then_some(db)
}

pub(crate) fn parse_flag(text: &str) -> Option<bool> {
    let text = clean_text(text).to_ascii_lowercase();
    match text.as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

pub(crate) fn layer_for_description(description: &str) -> LyricsLayer {
    let lower = description.to_ascii_lowercase();
    if lower.contains("translat") {
        LyricsLayer::Translation
    } else if lower.contains("roman")
        || lower.contains("reading")
        || lower.contains("furigana")
        || lower.contains("ruby")
    {
        LyricsLayer::Reading
    } else {
        LyricsLayer::Main
    }
}

/// Language from an LRC `[la:xx]` or `[lang:xx]` header line.
pub(crate) fn lrc_language(body: &str) -> Option<String> {
    for line in body.lines() {
        let line = line.trim_start_matches('\u{feff}').trim();
        for prefix in ["[la:", "[lang:", "[language:"] {
            if let (Some(head), Some(rest)) = (line.get(..prefix.len()), line.get(prefix.len()..))
                && head.eq_ignore_ascii_case(prefix)
                && let Some((value, _)) = rest.split_once(']')
                && !value.trim().is_empty()
            {
                return Some(value.trim().to_ascii_lowercase());
            }
        }
    }
    None
}

fn looks_like_ttml(body: &str) -> bool {
    let trimmed = body.trim_start();
    trimmed.starts_with("<?xml") || (trimmed.contains("<tt") && trimmed.contains("</tt>"))
}

/// A timestamp body after `[` or `<`: digits, `:`, digits, optional fraction, then `close`.
fn timestamp_body(bytes: &[u8], mut i: usize, close: u8) -> bool {
    let start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == start || i - start > 4 {
        return false;
    }
    if bytes.get(i) != Some(&b':') {
        return false;
    }
    i += 1;
    let seconds_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == seconds_start || i - seconds_start > 2 {
        return false;
    }
    if bytes.get(i).is_some_and(|byte| matches!(*byte, b'.' | b',' | b':')) {
        i += 1;
        let fraction_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == fraction_start {
            return false;
        }
    }
    bytes.get(i) == Some(&close)
}

fn has_timestamps(body: &str, open: u8, close: u8) -> bool {
    let bytes = body.as_bytes();
    let mut i = 0;
    while i + 5 < bytes.len() {
        if bytes[i] == open && timestamp_body(bytes, i + 1, close) {
            return true;
        }
        i += 1;
    }
    false
}

pub(crate) fn has_enhanced_lrc(body: &str) -> bool {
    has_timestamps(body, b'<', b'>')
}

pub(crate) fn detect_lyrics_format(body: &str) -> LyricsFormat {
    if looks_like_ttml(body) {
        LyricsFormat::Ttml
    } else if has_enhanced_lrc(body) {
        LyricsFormat::EnhancedLrc
    } else if has_timestamps(body, b'[', b']') {
        LyricsFormat::Lrc
    } else {
        LyricsFormat::Plain
    }
}

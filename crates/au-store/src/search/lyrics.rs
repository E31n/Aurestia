//! Finding the line of the chosen lyrics that matched.

use nucleo_matcher::Matcher;

use super::query::{Query, mask_of, normalize_text, score_haystack};

pub(super) struct LyricLineLite {
    pub(super) text: String,
    pub(super) start_ms: Option<u32>,
}

pub(super) fn parse_lyric_lines(body: &str) -> Vec<LyricLineLite> {
    let mut lines = Vec::new();
    for raw in body.split(['\n', '\r']) {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            let (stamps, rest, had_tag) = split_leading_tags(line);
            if !stamps.is_empty() {
                let text = rest.trim();
                if !text.is_empty() {
                    for stamp in stamps {
                        lines.push(LyricLineLite {
                            text: text.to_owned(),
                            start_ms: Some(stamp),
                        });
                    }
                }
                continue;
            }
            if had_tag && is_metadata_tag(line) {
                continue;
            }
        }
        lines.push(LyricLineLite {
            text: line.to_owned(),
            start_ms: None,
        });
    }
    lines
}

fn split_leading_tags(line: &str) -> (Vec<u32>, &str, bool) {
    let mut stamps = Vec::new();
    let mut rest = line;
    let mut had_tag = false;
    while let Some(after_open) = rest.strip_prefix('[') {
        let Some((tag, after_close)) = after_open.split_once(']') else {
            break;
        };
        had_tag = true;
        if let Some(ms) = parse_lrc_time(tag) {
            stamps.push(ms);
        }
        rest = after_close;
    }
    (stamps, rest, had_tag)
}

fn is_metadata_tag(line: &str) -> bool {
    let Some(after_open) = line.strip_prefix('[') else {
        return false;
    };
    let Some((tag, _)) = after_open.split_once(']') else {
        return false;
    };
    tag.contains(':')
}

fn parse_lrc_time(tag: &str) -> Option<u32> {
    let text = tag.trim();
    let mut parts = text.split(':');
    let first = parts.next()?.trim();
    let second = parts.next()?.trim();
    let third = parts.next().map(str::trim);
    if parts.next().is_some() || first.is_empty() || second.is_empty() {
        return None;
    }
    let (hours, minutes, seconds_raw) = match third {
        Some(third) => (parse_digits(first)?, parse_digits(second)?, third),
        None => (0, parse_digits(first)?, second),
    };
    let (seconds, fraction_ms) = split_seconds(seconds_raw)?;
    let total_seconds = hours
        .checked_mul(3_600)?
        .checked_add(minutes.checked_mul(60)?)?
        .checked_add(seconds)?;
    let total_ms = total_seconds.checked_mul(1_000)?.checked_add(fraction_ms)?;
    u32::try_from(total_ms).ok()
}

fn parse_digits(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn split_seconds(raw: &str) -> Option<(u64, u64)> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let (whole, fraction) = match raw.find(['.', ',']) {
        Some(index) => (&raw[..index], Some(&raw[index + 1..])),
        None => (raw, None),
    };
    let seconds = parse_digits(whole.trim())?;
    let fraction_ms = match fraction {
        Some(fraction) => {
            let fraction = fraction.trim();
            if fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            let mut ms = 0u64;
            let mut scale = 100u64;
            for byte in fraction.bytes().take(3) {
                ms += u64::from(byte - b'0') * scale;
                scale /= 10;
            }
            ms
        }
        None => 0,
    };
    Some((seconds, fraction_ms))
}

pub(super) fn best_lyric_line(
    query: &Query,
    lines: &[LyricLineLite],
    matcher: &mut Matcher,
) -> Option<(String, Option<u32>, u32)> {
    let mut best_full: Option<(usize, u32)> = None;
    let mut best_partial: Option<(usize, usize)> = None;
    for (index, line) in lines.iter().enumerate() {
        let normalized = normalize_text(&line.text);
        if normalized.is_empty() {
            continue;
        }
        let mask = mask_of(&normalized);
        if let Some(score) = score_haystack(query, &normalized, &normalized, mask, matcher) {
            if best_full.is_none_or(|(_, best)| score > best) {
                best_full = Some((index, score));
            }
        } else if best_full.is_none() {
            let hits = query
                .tokens
                .iter()
                .filter(|token| normalized.contains(token.text.as_str()))
                .count();
            if hits > 0 && best_partial.is_none_or(|(_, best_hits)| hits > best_hits) {
                best_partial = Some((index, hits));
            }
        }
    }
    let chosen = best_full.or_else(|| best_partial.map(|(index, _)| (index, 0)));
    chosen.and_then(|(index, score)| {
        let line = lines.get(index)?;
        Some((line.text.clone(), line.start_ms, score))
    })
}

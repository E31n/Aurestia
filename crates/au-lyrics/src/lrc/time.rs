//! Timestamps and offsets written in LRC tags.

/// Milliseconds of a `mm:ss`, `hh:mm:ss` or comma-decimal timestamp.
pub(super) fn parse_time_tag(raw: &str) -> Option<u32> {
    let text = raw.trim();
    let mut pieces = text.split(':');
    let first = pieces.next()?.trim();
    let second = pieces.next()?.trim();
    let third = pieces.next().map(str::trim);
    if pieces.next().is_some() || first.is_empty() || second.is_empty() {
        return None;
    }
    let (hours, minutes, seconds) = match third {
        Some(third) => (parse_digits(first)?, parse_digits(second)?, third),
        None => (0, parse_digits(first)?, second),
    };
    let (seconds, fraction_ms) = split_seconds(seconds)?;
    let total_seconds = hours
        .checked_mul(3_600)?
        .checked_add(minutes.checked_mul(60)?)?
        .checked_add(seconds)?;
    let total_ms = total_seconds.checked_mul(1_000)?.checked_add(fraction_ms)?;
    u32::try_from(total_ms).ok()
}

pub(super) fn parse_offset(raw: &str) -> Option<i64> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }
    let text = text.strip_prefix('+').unwrap_or(text);
    text.parse::<i64>().ok()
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
        Some(fraction) => fraction_ms(fraction.trim())?,
        None => 0,
    };
    Some((seconds, fraction_ms))
}

fn fraction_ms(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let mut ms = 0u64;
    let mut scale = 100u64;
    for byte in text.bytes().take(3) {
        ms += u64::from(byte - b'0') * scale;
        scale /= 10;
    }
    Some(ms)
}

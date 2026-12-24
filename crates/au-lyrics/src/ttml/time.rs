//! Timestamps written in TTML attributes.

/// Milliseconds of a TTML clock or offset time.
pub(super) fn parse_time(raw: &str) -> Option<u32> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }
    if text.contains(':') {
        return parse_clock(text);
    }
    let lower = text.to_ascii_lowercase();
    if let Some(number) = lower.strip_suffix("ms") {
        return parse_offset_time(number, 1.0);
    }
    if let Some(number) = lower.strip_suffix('s') {
        return parse_offset_time(number, 1_000.0);
    }
    if let Some(number) = lower.strip_suffix('m') {
        return parse_offset_time(number, 60_000.0);
    }
    if let Some(number) = lower.strip_suffix('h') {
        return parse_offset_time(number, 3_600_000.0);
    }
    parse_offset_time(&lower, 1_000.0)
}

fn parse_clock(text: &str) -> Option<u32> {
    let parts: Vec<&str> = text.split(':').collect();
    let (hours, minutes, seconds) = match parts.as_slice() {
        [minutes, seconds] => (0u64, parse_integer(minutes.trim())?, *seconds),
        [hours, minutes, seconds] => (
            parse_integer(hours.trim())?,
            parse_integer(minutes.trim())?,
            *seconds,
        ),
        _ => return None,
    };
    let (whole_seconds, fraction) = split_seconds(seconds.trim())?;
    let total = hours
        .checked_mul(3_600_000)?
        .checked_add(minutes.checked_mul(60_000)?)?
        .checked_add(whole_seconds.checked_mul(1_000)?)?
        .checked_add(fraction)?;
    u32::try_from(total).ok()
}

fn split_seconds(text: &str) -> Option<(u64, u64)> {
    let (whole, fraction) = match text.find(['.', ',']) {
        Some(index) => (&text[..index], Some(&text[index + 1..])),
        None => (text, None),
    };
    let whole_seconds = parse_integer(whole.trim())?;
    let fraction = match fraction {
        Some(fraction) => fraction_ms(fraction.trim())?,
        None => 0,
    };
    Some((whole_seconds, fraction))
}

fn fraction_ms(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let mut millis = 0u64;
    let mut scale = 100u64;
    for byte in text.bytes().take(3) {
        millis += u64::from(byte - b'0') * scale;
        scale /= 10;
    }
    Some(millis)
}

fn parse_integer(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn parse_offset_time(number: &str, unit_ms: f64) -> Option<u32> {
    let text = number.trim().strip_prefix('+').unwrap_or(number.trim());
    if text.is_empty() || text.starts_with('-') {
        return None;
    }
    let cleaned = text.replace(',', ".");
    let value: f64 = cleaned.parse().ok()?;
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    let millis = (value * unit_ms).round();
    if millis >= f64::from(u32::MAX) {
        return Some(u32::MAX);
    }
    Some(millis as u32)
}

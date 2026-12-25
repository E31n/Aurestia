//! Jellyfin's ticks and dates.

use au_contracts::ids::UnixMs;

const TICKS_PER_MS: i64 = 10_000;

pub(crate) fn ticks_to_ms(ticks: i64) -> u32 {
    let ms = ticks.max(0) / TICKS_PER_MS;
    u32::try_from(ms).unwrap_or(u32::MAX)
}

pub(crate) fn ms_to_ticks(ms: u32) -> i64 {
    i64::from(ms).saturating_mul(TICKS_PER_MS)
}

pub(crate) fn timestamp_ms(text: &str) -> Option<UnixMs> {
    text.trim()
        .parse::<jiff::Timestamp>()
        .ok()
        .map(|at| at.as_millisecond())
}

pub(crate) fn cursor_from_ms(at: UnixMs) -> Option<String> {
    jiff::Timestamp::from_millisecond(at).ok().map(|at| at.to_string())
}

pub(crate) fn is_cursor(text: &str) -> bool {
    text.trim().parse::<jiff::Timestamp>().is_ok()
}

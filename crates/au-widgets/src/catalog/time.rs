//! Local days and wall-clock time, from the engine's clock.

use au_contracts::ids::UnixMs;

pub(crate) const MINUTE_MS: i64 = 60_000;
pub(crate) const HOUR_MS: i64 = 3_600_000;
pub(crate) const DAY_MS: i64 = 86_400_000;

/// The wall clock with the local offset applied.
pub(crate) fn local_ms(at: UnixMs, offset_min: i32) -> i64 {
    at.saturating_add(i64::from(offset_min) * MINUTE_MS)
}

/// Days since 1970 in the user's local time.
pub(crate) fn local_day(at: UnixMs, offset_min: i32) -> i64 {
    local_ms(at, offset_min).div_euclid(DAY_MS)
}

/// The hour of the day, 0 to 23, in the user's local time.
pub(crate) fn local_hour(at: UnixMs, offset_min: i32) -> u32 {
    local_ms(at, offset_min).div_euclid(HOUR_MS).rem_euclid(24) as u32
}

/// `yyyymmdd`, as `DayTotal::day` keeps it.
pub(crate) fn yyyymmdd(day: i64) -> i32 {
    let (year, month, date) = civil_from_days(day);
    (year * 10_000 + i64::from(month) * 100 + i64::from(date)) as i32
}

/// Howard Hinnant's civil-from-days.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

//! Pure date, weekday and listening-duration helpers with no external date crate.

use au_contracts::ids::UnixMs;
use au_ui_kit::t;
use gpui_kit::SharedString;

/// Human-friendly total listening time (`2h 15m`, `12m`, `45s`, `0m`).
pub(crate) fn format_listening_time(ms: u64) -> SharedString {
    let total_s = ms / 1000;
    let hours = total_s / 3600;
    let minutes = (total_s % 3600) / 60;
    if hours > 0 {
        t!("discover.time-hours-minutes", hours = hours, minutes = minutes)
    } else if minutes > 0 {
        t!("discover.time-minutes", minutes = minutes)
    } else if total_s > 0 {
        t!("discover.time-seconds", seconds = total_s)
    } else {
        t!("discover.time-none")
    }
}

/// Formats a `UnixMs` timestamp as `YYYY-MM-DD` (UTC).
pub(crate) fn format_date_ms(ms: UnixMs) -> String {
    let days = ms.div_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Formats a `yyyymmdd` date as `YYYY-MM-DD`.
pub(crate) fn format_yyyymmdd(value: i32) -> String {
    match split_yyyymmdd(value) {
        Some((year, month, day)) => format!("{year:04}-{month:02}-{day:02}"),
        None => value.to_string(),
    }
}

/// Days since 1970-01-01 for a `yyyymmdd` date.
pub(crate) fn day_number(value: i32) -> Option<i64> {
    let (year, month, day) = split_yyyymmdd(value)?;
    Some(days_from_civil(year, month, day))
}

/// Turns days since 1970-01-01 back into `yyyymmdd`.
pub(crate) fn yyyymmdd_from_days(days: i64) -> i32 {
    let (year, month, day) = civil_from_days(days);
    (year * 10_000 + i64::from(month) * 100 + i64::from(day)) as i32
}

/// Splits a `yyyymmdd` integer into `(year, month, day)`.
pub(crate) fn split_yyyymmdd(value: i32) -> Option<(i64, u32, u32)> {
    if value < 10_000 {
        return None;
    }
    let year = i64::from(value / 10_000);
    let month = ((value / 100) % 100) as u32;
    let day = (value % 100) as u32;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some((year, month, day))
}

/// Returns weekday index `0 = Monday .. 6 = Sunday` for a `yyyymmdd` date.
pub(crate) fn weekday_from_yyyymmdd(value: i32) -> Option<usize> {
    let days = day_number(value)?;
    // 1970-01-01 (day 0) was Thursday (index 3 in Mon=0..Sun=6).
    Some((days + 3).rem_euclid(7) as usize)
}

pub(crate) fn weekday_label(index: usize) -> SharedString {
    match index {
        0 => t!("discover.day-mon"),
        1 => t!("discover.day-tue"),
        2 => t!("discover.day-wed"),
        3 => t!("discover.day-thu"),
        4 => t!("discover.day-fri"),
        5 => t!("discover.day-sat"),
        _ => t!("discover.day-sun"),
    }
}

/// Maps `value / max` into heat-map intensity level `0..=4`.
pub(crate) fn heat_level(value: u64, max: u64) -> u8 {
    if value == 0 || max == 0 {
        return 0;
    }
    let ratio = value as f64 / max as f64;
    if ratio >= 0.75 {
        4
    } else if ratio >= 0.5 {
        3
    } else if ratio >= 0.25 {
        2
    } else {
        1
    }
}

/// Howard Hinnant's civil-to-days conversion (days since 1970-01-01).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let month = i64::from(month);
    let day = i64::from(day);
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Howard Hinnant's days-to-civil conversion.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

//! Filters and the ways numbers, times and dates are written.

use std::fmt::Write as _;

use serde_json::Value;

use super::{Filter, Resolved};
use crate::blocks::values::Clock;

pub(super) fn apply_filter<'v>(value: Resolved<'v>, filter: &Filter, clock: Clock) -> Resolved<'v> {
    let on_the_wall = |ms: i64| ms.saturating_add(i64::from(clock.utc_offset_min) * 60_000);
    match filter {
        Filter::Or(text) => {
            if value.is_empty() {
                Resolved::Owned(Value::String(text.to_string()))
            } else {
                value
            }
        }
        _ if matches!(&value, Resolved::Missing) => Resolved::Missing,
        Filter::Upper => Resolved::Owned(Value::String(value.display_limited(500).to_uppercase())),
        Filter::Time => numeric_text(&value, push_time),
        Filter::Hours => numeric_text(&value, push_hours),
        Filter::Number => grouped_filter(&value),
        Filter::Percent => numeric_text(&value, push_percent),
        Filter::Round => rounded_filter(&value),
        Filter::Clock => time_text(&value, |out, ms| push_clock(out, on_the_wall(ms))),
        Filter::Date => time_text(&value, |out, ms| push_date(out, on_the_wall(ms))),
        Filter::Day => time_text(&value, |out, ms| push_day(out, on_the_wall(ms))),
        Filter::Ago => time_text(&value, |out, ms| push_ago(out, ms, clock.now_ms)),
        Filter::Scale([from, to, low, high]) => match value.as_f64() {
            Some(n) => {
                let part = ((n - from) / (to - from)).clamp(0.0, 1.0);
                Resolved::Owned(Value::from(low + part * (high - low)))
            }
            None => Resolved::Missing,
        },
        Filter::Plural(one, many) => match value.as_f64() {
            Some(n) if (n.abs() - 1.0).abs() < f64::EPSILON => Resolved::Owned(Value::String(one.to_string())),
            Some(_) => Resolved::Owned(Value::String(many.to_string())),
            None => Resolved::Owned(Value::String(value.display_limited(500))),
        },
    }
}

/// Numeric filters keep text they cannot read as it was: a title through `|number` stays a title.
fn numeric_text<'v>(value: &Resolved<'v>, write: impl FnOnce(&mut String, f64)) -> Resolved<'v> {
    match value.as_f64() {
        Some(number) if number.is_finite() => {
            let mut out = String::new();
            write(&mut out, number);
            Resolved::Owned(Value::String(out))
        }
        Some(_) => Resolved::Owned(Value::String(value.display_limited(500))),
        None => Resolved::Owned(Value::String(value.display_limited(500))),
    }
}

/// JSON integers stay exact through `|number`, however large they are.
fn grouped_filter<'v>(value: &Resolved<'v>) -> Resolved<'v> {
    match value.as_value() {
        Some(Value::Number(number)) if number.is_i64() || number.is_u64() => {
            let mut digits = String::new();
            push_json_number(&mut digits, number);
            let mut out = String::new();
            push_grouped_digits(&mut out, &digits);
            Resolved::Owned(Value::String(out))
        }
        Some(Value::String(text)) => match text.trim().parse::<i128>() {
            Ok(integer) => {
                let mut out = String::new();
                push_grouped_digits(&mut out, &integer.to_string());
                Resolved::Owned(Value::String(out))
            }
            Err(_) => numeric_text(value, push_grouped),
        },
        _ => numeric_text(value, push_grouped),
    }
}

/// JSON integers stay exact through `|round` as well.
fn rounded_filter<'v>(value: &Resolved<'v>) -> Resolved<'v> {
    if let Some(Value::Number(number)) = value.as_value()
        && (number.is_i64() || number.is_u64())
    {
        let mut out = String::new();
        push_json_number(&mut out, number);
        return Resolved::Owned(Value::String(out));
    }
    numeric_text(value, push_rounded)
}

fn time_text<'v>(value: &Resolved<'v>, write: impl FnOnce(&mut String, i64)) -> Resolved<'v> {
    match value.as_f64() {
        Some(number) if number.is_finite() && number.abs() < 9.2e18 => {
            let mut out = String::new();
            write(&mut out, number.round() as i64);
            Resolved::Owned(Value::String(out))
        }
        _ => Resolved::Owned(Value::String(value.display_limited(500))),
    }
}

pub(crate) fn push_json_number(out: &mut String, number: &serde_json::Number) {
    if let Some(integer) = number.as_i64() {
        let _ = write!(out, "{integer}");
    } else if let Some(integer) = number.as_u64() {
        let _ = write!(out, "{integer}");
    } else if let Some(float) = number.as_f64() {
        push_f64(out, float);
    }
}

/// Plain decimal, never an exponent, and never negative zero.
fn push_f64(out: &mut String, value: f64) {
    if !value.is_finite() {
        return;
    }
    if value == 0.0 {
        out.push('0');
        return;
    }
    let start = out.len();
    let _ = write!(out, "{value}");
    if out[start..].ends_with(".0") {
        out.truncate(out.len() - 2);
    }
}

fn push_grouped(out: &mut String, value: f64) {
    if !value.is_finite() {
        return;
    }
    if value == 0.0 {
        out.push('0');
        return;
    }
    let mut plain = String::new();
    push_f64(&mut plain, value);
    push_grouped_digits(out, &plain);
}

fn push_grouped_digits(out: &mut String, plain: &str) {
    let (sign, digits) = match plain.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", plain),
    };
    out.push_str(sign);
    let (integer, fraction) = match digits.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (digits, None),
    };
    let first = match integer.len() % 3 {
        0 => 3,
        other => other,
    };
    for (i, ch) in integer.chars().enumerate() {
        if i > 0 && i >= first && (i - first).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(ch);
    }
    if let Some(fraction) = fraction {
        out.push('.');
        out.push_str(fraction);
    }
}

fn push_time(out: &mut String, seconds: f64) {
    if !seconds.is_finite() {
        return;
    }
    if seconds < 0.0 {
        out.push('-');
    }
    let total = seconds.abs().floor();
    if !total.is_finite() || total > u64::MAX as f64 {
        out.push('0');
        return;
    }
    let seconds = total as u64;
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let rest = seconds % 60;
    if hours > 0 {
        let _ = write!(out, "{hours}:{minutes:02}:{rest:02}");
    } else {
        let _ = write!(out, "{minutes}:{rest:02}");
    }
}

fn push_hours(out: &mut String, minutes: f64) {
    if !minutes.is_finite() {
        return;
    }
    if minutes < 0.0 {
        out.push('-');
    }
    let total = minutes.abs().round();
    if !total.is_finite() || total > u64::MAX as f64 {
        out.push('0');
        return;
    }
    let total = total as u64;
    let hours = total / 60;
    let rest = total % 60;
    if hours == 0 {
        let _ = write!(out, "{rest} min");
    } else if rest == 0 {
        let _ = write!(out, "{hours} h");
    } else {
        let _ = write!(out, "{hours} h {rest} min");
    }
}

fn push_percent(out: &mut String, value: f64) {
    let scaled = value * 100.0;
    if !scaled.is_finite() {
        push_f64(out, value);
        return;
    }
    let rounded = scaled.round();
    if !rounded.is_finite() {
        push_f64(out, value);
        return;
    }
    push_f64(out, if rounded == 0.0 { 0.0 } else { rounded });
    out.push('%');
}

fn push_rounded(out: &mut String, value: f64) {
    let rounded = value.round();
    if rounded.is_finite() {
        push_f64(out, if rounded == 0.0 { 0.0 } else { rounded });
    }
}

fn push_clock(out: &mut String, ms: i64) {
    let rem = ms.rem_euclid(86_400_000);
    let hours = rem / 3_600_000;
    let minutes = (rem % 3_600_000) / 60_000;
    let _ = write!(out, "{hours:02}:{minutes:02}");
}

fn push_date(out: &mut String, ms: i64) {
    let days = ms.div_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    let _ = write!(out, "{year:04}-{month:02}-{day:02}");
}

/// `Friday, 25 December`, as somebody would say it.
fn push_day(out: &mut String, ms: i64) {
    const DAYS: [&str; 7] = [
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
    ];
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let days = ms.div_euclid(86_400_000);
    let (_, month, day) = civil_from_days(days);
    // The first of January 1970 was a Thursday.
    let weekday = DAYS[days.rem_euclid(7) as usize];
    let month = MONTHS[(month as usize).clamp(1, 12) - 1];
    let _ = write!(out, "{weekday}, {day} {month}");
}

fn push_ago(out: &mut String, at_ms: i64, now_ms: i64) {
    let diff = now_ms.saturating_sub(at_ms);
    let future = diff < 0;
    let abs = diff.unsigned_abs();
    let (amount, unit_one, unit_many) = if abs < 60_000 {
        if abs < 1_000 {
            out.push_str(if future { "in a moment" } else { "just now" });
            return;
        }
        (abs / 1_000, "second", "seconds")
    } else if abs < 3_600_000 {
        (abs / 60_000, "minute", "minutes")
    } else if abs < 86_400_000 {
        (abs / 3_600_000, "hour", "hours")
    } else if abs < 2_592_000_000 {
        (abs / 86_400_000, "day", "days")
    } else if abs < 31_536_000_000 {
        (abs / 2_592_000_000, "month", "months")
    } else {
        (abs / 31_536_000_000, "year", "years")
    };
    let unit = if amount == 1 { unit_one } else { unit_many };
    if future {
        let _ = write!(out, "in {amount} {unit}");
    } else {
        let _ = write!(out, "{amount} {unit} ago");
    }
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

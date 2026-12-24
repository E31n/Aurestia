//! Fractional ranks between neighbours, compared as bytes.
//!
//! Ranks use base-62 digits in ASCII order. A rank is never empty and never only zeros, because nothing could be put
//! before it then. When there is no room left between two neighbours, the caller spreads the whole playlist anew.

const ALPHABET: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const MAX_LEN: usize = 63;
const MIDDLE: u8 = 31;

/// A rank strictly between `low` and `high`, or `None` when the gap is used up.
pub(super) fn between(low: Option<&str>, high: Option<&str>) -> Option<String> {
    let low_digits = match low {
        Some(text) => Some(parse_digits(text)?),
        None => None,
    };
    let high_digits = match high {
        Some(text) => Some(parse_digits(text)?),
        None => None,
    };
    if let (Some(low), Some(high)) = (&low_digits, &high_digits)
        && low >= high
    {
        return None;
    }
    let out = match (&low_digits, &high_digits) {
        (None, None) => vec![MIDDLE],
        (Some(low), None) => successor(Some(low.as_slice()))?,
        (None, Some(high)) => predecessor(high)?,
        (Some(low), Some(high)) => between_both(low, high)?,
    };
    if out.is_empty() || out.len() > MAX_LEN || out.iter().all(|&digit| digit == 0) {
        return None;
    }
    let mut text = String::with_capacity(out.len());
    for digit in out {
        text.push(char::from(ALPHABET[usize::from(digit)]));
    }
    Some(text)
}

/// `count` evenly spaced ranks over the whole range, with spare room on both ends.
pub(super) fn spread(count: usize) -> Option<Vec<String>> {
    if count == 0 {
        return Some(Vec::new());
    }
    let width = usize::try_from(digits(count)).ok()? + 4;
    let width = width.min(MAX_LEN);
    let base = 62u128.checked_pow(u32::try_from(width).ok()?)?;
    let count = u128::try_from(count).ok()?;
    if base <= count + 1 {
        return None;
    }
    let step = base / (count + 1);
    let mut out = Vec::with_capacity(usize::try_from(count).ok()?);
    for index in 1..=count {
        let value = step.checked_mul(index)?;
        out.push(encode_fixed(value, width)?);
    }
    Some(out)
}

fn digits_for(mut value: u128) -> u32 {
    let mut digits = 0;
    loop {
        digits += 1;
        value /= 62;
        if value == 0 {
            return digits;
        }
    }
}

fn digits(count: usize) -> u32 {
    digits_for(u128::try_from(count).unwrap_or(u128::MAX))
}

fn encode_fixed(mut value: u128, width: usize) -> Option<String> {
    let mut bytes = vec![b'0'; width];
    for slot in bytes.iter_mut().rev() {
        let digit = u8::try_from(value % 62).ok()?;
        *slot = ALPHABET[usize::from(digit)];
        value /= 62;
    }
    if value != 0 {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn parse_digits(text: &str) -> Option<Vec<u8>> {
    if text.is_empty() {
        return None;
    }
    text.bytes().map(digit).collect()
}

fn digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'A'..=b'Z' => Some(byte - b'A' + 10),
        b'a'..=b'z' => Some(byte - b'a' + 36),
        _ => None,
    }
}

/// A string greater than `low`, with no upper bound.
fn successor(low: Option<&[u8]>) -> Option<Vec<u8>> {
    let Some(low) = low.filter(|low| !low.is_empty()) else {
        return Some(vec![MIDDLE]);
    };
    if let Some(position) = low.iter().rposition(|&digit| digit < 61) {
        let mut out = low[..=position].to_vec();
        out[position] += 1;
        return (out.len() <= MAX_LEN).then_some(out);
    }
    if low.len() >= MAX_LEN {
        return None;
    }
    let mut out = low.to_vec();
    out.push(0);
    Some(out)
}

/// A non-empty string less than `high`, without an all-zero result.
fn predecessor(high: &[u8]) -> Option<Vec<u8>> {
    let (&first, rest) = high.split_first()?;
    let out = match first {
        0 => {
            let mut out = Vec::with_capacity(high.len() + 1);
            out.push(0);
            out.extend(predecessor(rest)?);
            out
        }
        1 => vec![0, MIDDLE],
        _ => vec![first / 2],
    };
    if out.len() > MAX_LEN || out.iter().all(|&digit| digit == 0) {
        return None;
    }
    Some(out)
}

fn between_both(low: &[u8], high: &[u8]) -> Option<Vec<u8>> {
    let common = low.iter().zip(high).take_while(|(left, right)| left == right).count();
    if common == low.len() {
        let tail = predecessor(&high[common..])?;
        let mut out = Vec::with_capacity(common + tail.len());
        out.extend_from_slice(&low[..common]);
        out.extend_from_slice(&tail);
        return (out.len() <= MAX_LEN && !all_zero(&out)).then_some(out);
    }
    if common == high.len() {
        return None;
    }
    let left = low[common];
    let right = high[common];
    if right >= left + 2 {
        let mut out = Vec::with_capacity(common + 1);
        out.extend_from_slice(&low[..common]);
        out.push(left + (right - left) / 2);
        return (out.len() <= MAX_LEN && !all_zero(&out)).then_some(out);
    }
    let tail = successor(low.get(common + 1..).filter(|suffix| !suffix.is_empty()))?;
    let mut out = Vec::with_capacity(common + 1 + tail.len());
    out.extend_from_slice(&low[..common]);
    out.push(left);
    out.extend_from_slice(&tail);
    (out.len() <= MAX_LEN && !all_zero(&out)).then_some(out)
}

fn all_zero(digits: &[u8]) -> bool {
    digits.iter().all(|&digit| digit == 0)
}

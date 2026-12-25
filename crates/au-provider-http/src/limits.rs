//! Bound allocation before deserialization, including fields skipped by serde.

pub(crate) const MAX_ITEMS: usize = 10_000;
const MAX_DEPTH: usize = 32;
const MAX_SEPARATORS: usize = 100_000;

pub(crate) fn bounded_json(bytes: &[u8]) -> bool {
    // This only counts structural bytes. The JSON decoder still checks the grammar.
    let mut counts = [0_usize; MAX_DEPTH];
    let mut depth = 0;
    let mut separators = 0;
    let mut quoted = false;
    let mut escaped = false;
    for &byte in bytes {
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
            continue;
        }
        match byte {
            b'"' => quoted = true,
            b'[' | b'{' => {
                if depth == MAX_DEPTH {
                    return false;
                }
                counts[depth] = 1;
                depth += 1;
            }
            b']' | b'}' => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            }
            b',' => {
                if depth == 0 {
                    return false;
                }
                counts[depth - 1] += 1;
                separators += 1;
                if counts[depth - 1] > MAX_ITEMS || separators > MAX_SEPARATORS {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0 && !quoted && str::from_utf8(bytes).is_ok()
}

pub(crate) fn text(raw: &str) -> String {
    raw.chars().filter(|ch| !ch.is_control()).take(1024).collect()
}

// Never truncate an opaque identifier. Two distinct songs could become the same one.
pub(crate) fn valid_id(id: &str) -> bool {
    id.len() <= 4096 && !id.trim().is_empty() && !matches!(id, "." | "..") && !id.chars().any(char::is_control)
}

pub(crate) fn valid_cursor(cursor: &str) -> bool {
    cursor.len() <= 4096 && !cursor.chars().any(char::is_control)
}

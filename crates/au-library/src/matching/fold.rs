//! Folding and cleaning text for match keys.

pub(crate) use au_store::smart::{fold_text, nfkc};

/// Removes punctuation, maps `&` and `#` to words, and collapses spaces.
pub(crate) fn clean_text(folded: &str) -> String {
    let mut out = String::with_capacity(folded.len());
    let mut gap = false;
    for ch in folded.chars() {
        if ch.is_whitespace() {
            gap = true;
            continue;
        }
        let word = match ch {
            '&' => Some("and"),
            '#' | '\u{266f}' => Some("sharp"),
            _ => None,
        };
        if let Some(word) = word {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(word);
            gap = true;
            continue;
        }
        if ch.is_control() || is_punctuation(ch) {
            continue;
        }
        if gap && !out.is_empty() {
            out.push(' ');
        }
        gap = false;
        out.push(ch);
    }
    out
}

fn is_punctuation(ch: char) -> bool {
    ch.is_ascii_punctuation()
        || matches!(
            ch as u32,
            0x00A1
                | 0x00AB
                | 0x00B6
                | 0x00B7
                | 0x00BB
                | 0x00BF
                | 0x2000..=0x206F
                | 0x2212
                | 0x3001..=0x303F
                | 0xFE10..=0xFE19
                | 0xFE30..=0xFE6F
                | 0xFF01..=0xFF0F
                | 0xFF1A..=0xFF20
                | 0xFF3B..=0xFF40
                | 0xFF5B..=0xFF65
        )
}

/// A stable non-empty token for a title that had no letters, digits or symbols left.
pub(crate) fn encode_fallback(s: &str) -> String {
    if s.is_empty() {
        return "u0".to_owned();
    }
    let mut out = String::new();
    for ch in s.chars() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push('u');
        out.push_str(&format!("{:x}", ch as u32));
    }
    out
}

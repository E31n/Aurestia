//! Shared by song matching and smart playlists.

use unicode_normalization::UnicodeNormalization;

pub fn nfkc(s: &str) -> String {
    s.nfkc().collect()
}

/// NFKC, case folding, diacritic removal and NFC. Punctuation and spacing stay for parsing.
pub fn fold_text(s: &str) -> String {
    let normalized = nfkc(s);
    let mut cased = String::with_capacity(normalized.len());
    for ch in normalized.chars() {
        match ch {
            'ß' | 'ẞ' => cased.push_str("ss"),
            'ς' => cased.push('σ'),
            'Æ' | 'æ' => cased.push_str("ae"),
            'Œ' | 'œ' => cased.push_str("oe"),
            'Ø' | 'ø' => cased.push('o'),
            'Ł' | 'ł' => cased.push('l'),
            'Đ' | 'đ' | 'Ð' | 'ð' => cased.push('d'),
            'Þ' | 'þ' => cased.push_str("th"),
            'ı' => cased.push('i'),
            _ => {
                for lower in ch.to_lowercase() {
                    cased.push(lower);
                }
            }
        }
    }
    let mut stripped = String::with_capacity(cased.len());
    for ch in cased.as_str().nfd() {
        if is_latin_diacritic(ch) && stripped.chars().next_back().is_some_and(is_latin_base) {
            continue;
        }
        stripped.push(ch);
    }
    stripped.as_str().nfc().collect()
}

fn is_latin_diacritic(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
    )
}

fn is_latin_base(ch: char) -> bool {
    ch.is_ascii_alphabetic() || matches!(ch as u32, 0x00C0..=0x024F | 0x1E00..=0x1EFF)
}

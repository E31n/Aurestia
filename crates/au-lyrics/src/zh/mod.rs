//! Mandarin readings, with tone marks for display.

mod phrases;

use pinyin::ToPinyin;

/// Preserve spacing, punctuation and any characters without a Mandarin reading.
pub fn pinyin(mut line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    while let Some(ch) = line.chars().next() {
        if let Some((reading, rest)) = phrases::prefix(line) {
            out.push_str(reading);
            line = rest;
        } else {
            if let Some(reading) = ch.to_pinyin() {
                out.push_str(reading.with_tone());
            } else {
                out.push(ch);
            }
            line = &line[ch.len_utf8()..];
        }
    }
    out
}

/// Use the same phrase choices as the display reading, including for traditional text.
pub fn for_search(text: &str) -> String {
    pinyin(text)
        .chars()
        .flat_map(char::to_lowercase)
        .filter_map(|ch| {
            Some(match ch {
                'ā' | 'á' | 'ǎ' | 'à' => 'a',
                'ē' | 'é' | 'ě' | 'è' | 'ê' | 'ế' | 'ề' => 'e',
                'ī' | 'í' | 'ǐ' | 'ì' => 'i',
                'ō' | 'ó' | 'ǒ' | 'ò' => 'o',
                'ū' | 'ú' | 'ǔ' | 'ù' | 'ü' | 'ǖ' | 'ǘ' | 'ǚ' | 'ǜ' => 'u',
                'ń' | 'ň' | 'ǹ' => 'n',
                'ḿ' => 'm',
                '\u{0300}' | '\u{0301}' | '\u{0304}' | '\u{030c}' => return None,
                _ => ch,
            })
        })
        .collect()
}

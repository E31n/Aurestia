//! Where a line may break, and how its pieces fit into rows.

use std::ops::Range;

use au_contracts::lyrics::LyricLine;

/// A piece of a line that is never cut: a word, or one character of a script that
/// breaks between characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// First byte in the line's text.
    pub from: usize,
    /// Byte after the last one.
    pub to: usize,
    /// The word this piece belongs to, if any.
    pub word: Option<usize>,
}

/// Splits a line into pieces that are never broken inside, at word boundaries and where
/// Japanese and Chinese break between characters. Line-break rules keep closing
/// punctuation with the character before it and opening punctuation with the one after.
pub fn units(line: &LyricLine) -> Vec<Unit> {
    split(&line.text, |byte| word_at(line, byte))
}

/// The byte offsets of the allowed rows of `widths` within `max_width`, at most `max_lines`.
///
/// A piece wider than the whole row sits on a row of its own instead of being cut.
pub fn wrap_rows(widths: &[f32], max_width: f32, max_lines: usize) -> Vec<Range<usize>> {
    let max_lines = max_lines.max(1);
    let mut rows = Vec::new();
    let mut row_start = 0;
    let mut row_width = 0.0_f32;
    for (index, width) in widths.iter().enumerate() {
        let width = width.max(0.0);
        if index > row_start && row_width + width > max_width {
            rows.push(row_start..index);
            if rows.len() >= max_lines {
                return rows;
            }
            row_start = index;
            row_width = width;
        } else {
            row_width += width;
        }
    }
    if row_start < widths.len() && rows.len() < max_lines {
        rows.push(row_start..widths.len());
    }
    rows
}

/// Whether the first strong character of `text` reads from the right.
pub fn is_rtl(text: &str) -> bool {
    for ch in text.chars() {
        if is_rtl_char(ch) {
            return true;
        }
        if ch.is_alphabetic() {
            return false;
        }
    }
    false
}

pub(crate) fn split(text: &str, word_at: impl Fn(usize) -> Option<usize>) -> Vec<Unit> {
    let mut out = Vec::new();
    let mut current: Option<(usize, usize, Option<usize>)> = None;
    let mut prev: Option<char> = None;
    let mut prev_space = false;
    for (index, ch) in text.char_indices() {
        let end = index + ch.len_utf8();
        if ch == '\n' || ch == '\r' {
            push(&mut out, &mut current);
            prev = Some(ch);
            prev_space = true;
            continue;
        }
        let space = ch.is_whitespace();
        let word = word_at(index);
        let start_new = match current {
            None => true,
            Some(_) if space => false,
            Some(_) if prev_space => true,
            Some((_, _, current_word)) => {
                let glue = is_closing(ch) || prev.is_some_and(is_opening);
                !glue
                    && (current_word != word
                        || is_cjk_char(ch)
                        || prev.is_some_and(is_cjk_char))
            }
        };
        if start_new {
            push(&mut out, &mut current);
            current = Some((index, end, word));
        } else if let Some((_, to, _)) = &mut current {
            *to = end;
        }
        prev = Some(ch);
        prev_space = space;
    }
    push(&mut out, &mut current);
    out
}

fn push(out: &mut Vec<Unit>, current: &mut Option<(usize, usize, Option<usize>)>) {
    if let Some((from, to, word)) = current.take() {
        out.push(Unit { from, to, word });
    }
}

fn word_at(line: &LyricLine, byte: usize) -> Option<usize> {
    line.words
        .iter()
        .position(|word| (word.from as usize) <= byte && byte < (word.to as usize))
}

fn is_closing(ch: char) -> bool {
    matches!(
        ch,
        '、' | '。'
            | '，'
            | '．'
            | '！'
            | '？'
            | '：'
            | '；'
            | '）'
            | '］'
            | '｝'
            | '」'
            | '』'
            | '】'
            | '》'
            | '〉'
            | '〕'
            | '”'
            | '’'
            | ','
            | '.'
            | '!'
            | '?'
            | ':'
            | ';'
            | ')'
            | ']'
            | '}'
            | '…'
            | '—'
            | 'ー'
            | '々'
            | 'ぁ'
            | 'ぃ'
            | 'ぅ'
            | 'ぇ'
            | 'ぉ'
            | 'っ'
            | 'ゃ'
            | 'ゅ'
            | 'ょ'
            | 'ゎ'
            | 'ァ'
            | 'ィ'
            | 'ゥ'
            | 'ェ'
            | 'ォ'
            | 'ッ'
            | 'ャ'
            | 'ュ'
            | 'ョ'
            | 'ヮ'
            | 'ヵ'
            | 'ヶ'
    )
}

fn is_opening(ch: char) -> bool {
    matches!(
        ch,
        '(' | '[' | '{' | '「' | '『' | '（' | '［' | '｛' | '【' | '《' | '〈' | '〔' | '“' | '‘'
    )
}

fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3040..=0x309F
            | 0x30A0..=0x30FF
            | 0x31F0..=0x31FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFF66..=0xFF9F
            | 0xAC00..=0xD7AF
            | 0x20000..=0x2FA1F
    )
}

fn is_rtl_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0590..=0x05FF
            | 0x0600..=0x06FF
            | 0x0700..=0x074F
            | 0x0750..=0x077F
            | 0x0780..=0x07BF
            | 0x07C0..=0x07FF
            | 0x0800..=0x083F
            | 0x0840..=0x085F
            | 0x0860..=0x086F
            | 0x0870..=0x089F
            | 0x08A0..=0x08FF
            | 0xFB1D..=0xFB4F
            | 0xFB50..=0xFDFF
            | 0xFE70..=0xFEFF
            | 0x10800..=0x10FFF
            | 0x1E800..=0x1EFFF
    )
}

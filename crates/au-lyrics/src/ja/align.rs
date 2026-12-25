//! Aligning a word's reading with the kanji of its surface.

use super::kana::{is_kana, is_kanji, to_hiragana, to_hiragana_char};

/// A ruby reading over a byte range of the surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RubySpan {
    pub from: usize,
    pub to: usize,
    pub reading: String,
}

/// Returns ruby spans over the kanji runs of `surface`, using `reading` (kana).
pub fn align_reading(surface: &str, reading: &str) -> Vec<RubySpan> {
    let reading = to_hiragana(reading);
    let reading_chars: Vec<char> = reading.chars().collect();
    let surface_chars: Vec<(char, usize, usize)> = surface
        .char_indices()
        .map(|(offset, c)| (c, offset, offset + c.len_utf8()))
        .collect();
    if surface_chars.is_empty() || reading_chars.is_empty() {
        return Vec::new();
    }

    let mut matched: Vec<Option<usize>> = vec![None; surface_chars.len()];
    let mut reading_pos = 0;
    let mut i = 0;
    while i < surface_chars.len() {
        if !is_kana(surface_chars[i].0) {
            i += 1;
            continue;
        }
        let start = i;
        let mut run = Vec::new();
        while i < surface_chars.len() && is_kana(surface_chars[i].0) {
            run.push(to_hiragana_char(surface_chars[i].0));
            i += 1;
        }
        if let Some(pos) = find_subsequence(&reading_chars, &run, reading_pos) {
            for (k, _) in run.iter().enumerate() {
                matched[start + k] = Some(pos + k);
            }
            reading_pos = pos + run.len();
        } else {
            for (k, c) in run.iter().enumerate() {
                if let Some(pos) = find_char(&reading_chars, *c, reading_pos) {
                    matched[start + k] = Some(pos);
                    reading_pos = pos + 1;
                }
            }
        }
    }

    let mut spans = Vec::new();
    let mut i = 0;
    while i < surface_chars.len() {
        if !is_kanji(surface_chars[i].0) {
            i += 1;
            continue;
        }
        let start = i;
        while i < surface_chars.len() && is_kanji(surface_chars[i].0) {
            i += 1;
        }
        let end = i;
        let reading_start = matched[..start]
            .iter()
            .rev()
            .flatten()
            .next()
            .map_or(0, |pos| *pos + 1);
        let reading_end = matched[end..]
            .iter()
            .flatten()
            .next()
            .copied()
            .unwrap_or(reading_chars.len());
        if reading_start < reading_end {
            let text: String = reading_chars[reading_start..reading_end].iter().copied().collect();
            spans.push(RubySpan {
                from: surface_chars[start].1,
                to: surface_chars[end - 1].2,
                reading: text,
            });
        }
    }
    spans
}

fn find_subsequence(haystack: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || from >= haystack.len() || needle.len() > haystack.len() - from {
        return None;
    }
    (from..=haystack.len() - needle.len())
        .find(|&start| &haystack[start..start + needle.len()] == needle)
}

fn find_char(haystack: &[char], needle: char, from: usize) -> Option<usize> {
    if from >= haystack.len() {
        return None;
    }
    (from..haystack.len()).find(|&i| haystack[i] == needle)
}

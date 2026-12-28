//! Combine pronunciations supplied with lyrics and readings from the active dictionary.
use std::borrow::Cow;

use au_contracts::lyrics::LyricLine;

use super::kana::{is_kana, is_kanji};
use super::{Japanese, kana_to_romaji, particle_romaji};
use crate::detect::{Lang, language};

/// Apply explicit furigana before segmentation. The original text and syllable
/// offsets stay intact, even for a nonstandard reading chosen by the singer.
fn spoken(line: &LyricLine) -> Option<Cow<'_, str>> {
    if line.ruby.is_empty() {
        return Some(Cow::Borrowed(&line.text));
    }
    let mut text = String::with_capacity(line.text.len());
    let mut cursor = 0;
    for ruby in &line.ruby {
        let (from, to) = (ruby.from as usize, ruby.to as usize);
        let prefix = line.text.get(cursor..from)?;
        if to <= from || !line.text.is_char_boundary(to) || !ruby.reading.chars().any(is_kana) {
            return None;
        }
        text.push_str(prefix);
        text.push_str(&ruby.reading);
        cursor = to;
    }
    text.push_str(&line.text[cursor..]);
    Some(Cow::Owned(text))
}

/// Use only known pronunciations without a dictionary. A partially converted
/// line containing unread kanji must still offer the dictionary in Lyrics.
pub fn annotate_kana(line: &mut LyricLine) {
    if line.romanized.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        return;
    }
    let Some(kana) = spoken(line) else { return };
    if kana.chars().any(is_kanji) || !kana.chars().any(is_kana) {
        return;
    }
    // A supplied reading such as 葉 → は is literal, never a grammatical
    // particle inferred from the substituted text.
    let reading = if line.ruby.is_empty() {
        basic_romaji(&kana)
    } else {
        kana_to_romaji(&kana)
    };
    if !reading.trim().is_empty() && language(&reading) != Lang::Ja {
        line.romanized = Some(reading);
    }
}

fn basic_romaji(kana: &str) -> String {
    let mut reading = String::new();
    let boundary = |ch: char| ch.is_whitespace() || ch.is_ascii_punctuation();
    for chunk in kana.split_inclusive(boundary) {
        let word = chunk.trim_end_matches(boundary);
        let separator = &chunk[word.len()..];
        // Respect explicit word boundaries. Only split an attached particle
        // on unambiguous short pronoun phrases, not the end of arbitrary words.
        let phrase = word.chars().next_back().and_then(|last| {
            let base = word.strip_suffix(last)?;
            let particle = particle_romaji(&word[base.len()..])?;
            matches!(
                base,
                "" | "わたし" | "あなた" | "きみ" | "ぼく" | "かれ" | "かのじょ" | "これ" | "それ" | "あれ"
            )
            .then_some((base, particle))
        });
        if let Some((base, particle)) = phrase {
            if !base.is_empty() {
                reading.push_str(&kana_to_romaji(base));
                reading.push(' ');
            }
            reading.push_str(particle);
        } else {
            reading.push_str(&kana_to_romaji(word));
        }
        reading.push_str(separator);
    }
    reading
}

impl Japanese {
    /// Supplied romanization takes priority. Supplied ruby takes priority on
    /// its own byte ranges; the dictionary can still fill in the rest.
    pub fn annotate_line(&self, line: &mut LyricLine) {
        if line.romanized.as_deref().is_none_or(|s| s.trim().is_empty()) {
            let text = spoken(line).unwrap_or(Cow::Borrowed(&line.text));
            let given = line.ruby.len() == 1
                && line.ruby[0].from == 0
                && line.ruby[0].to as usize == line.text.len()
                && matches!(text, Cow::Owned(_));
            line.romanized = Some(if given {
                kana_to_romaji(&text)
            } else {
                self.romaji(&text)
            });
        }
        let mut added = self.ruby(&line.text);
        if line.ruby.is_empty() {
            line.ruby = added;
        } else {
            added.retain(|span| !line.ruby.iter().any(|r| r.from < span.to && span.from < r.to));
            line.ruby.extend(added);
            line.ruby.sort_by_key(|r| r.from);
        }
    }
}

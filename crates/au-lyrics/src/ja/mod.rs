//! Japanese readings: furigana over kanji and Hepburn romaji.

mod align;
mod dict;
mod kana;

pub use align::{RubySpan, align_reading};
pub use dict::{DictSource, DictionaryFiles};
pub use kana::{kana_to_romaji, particle_romaji, romanize_kana, to_search};

use std::borrow::Cow;

use au_contracts::error::CoreError;
use au_contracts::library::Readings;
use au_contracts::lyrics::{LyricsDoc, Ruby};
use lindera::mode::Mode;
use lindera::segmenter::Segmenter;

use self::dict::load_dictionary;
use self::kana::{is_kana, is_kanji, to_hiragana};

/// Japanese readings backed by a lindera IPADIC dictionary.
pub struct Japanese {
    segmenter: Segmenter,
}

impl Japanese {
    /// Loads the dictionary and prepares the segmenter.
    pub fn load(dict: DictSource) -> Result<Self, CoreError> {
        let dictionary = load_dictionary(dict)?;
        let segmenter = Segmenter::new(Mode::Normal, dictionary, None);
        Ok(Self { segmenter })
    }

    /// Furigana over the kanji of `line`, with byte ranges into `line`.
    pub fn ruby(&self, line: &str) -> Vec<Ruby> {
        let mut rubies = Vec::new();
        for token in self.tokens(line) {
            let surface: &str = token.surface.as_ref();
            if !surface.chars().any(is_kanji) || !is_known_reading(surface, &token.reading) {
                continue;
            }
            for span in align_reading(surface, &token.reading) {
                rubies.push(Ruby {
                    from: to_u32(token.byte_start + span.from),
                    to: to_u32(token.byte_start + span.to),
                    reading: span.reading,
                });
            }
        }
        rubies
    }

    /// Hepburn romaji for `line`, keeping non-Japanese text as it is.
    pub fn romaji(&self, line: &str) -> String {
        let mut out = String::with_capacity(line.len());
        let mut cursor = 0;
        let mut last_word_like = false;
        for token in self.tokens(line) {
            if token.byte_start > cursor {
                let gap = &line[cursor..token.byte_start];
                out.push_str(gap);
                last_word_like = gap.chars().next_back().is_some_and(is_word_like);
            }
            let surface: &str = token.surface.as_ref();
            let word_like = surface.chars().any(is_word_like);
            if word_like && last_word_like && token.byte_start == cursor {
                out.push(' ');
            }
            out.push_str(&token_romaji(surface, &token.reading, &token.pos));
            last_word_like = word_like;
            cursor = token.byte_end;
        }
        if cursor < line.len() {
            out.push_str(&line[cursor..]);
        }
        out
    }

    /// Plain lower-case ASCII for search, with single spaces.
    pub fn reading_for_search(&self, text: &str) -> String {
        to_search(&self.romaji(text))
    }

    fn tokens(&self, line: &str) -> Vec<TokenInfo> {
        let Ok(tokens) = self.segmenter.segment(Cow::Borrowed(line)) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(tokens.len());
        for mut token in tokens {
            let pos = token.get_detail(0).unwrap_or("").to_owned();
            let reading = token.get_detail(7).unwrap_or("").to_owned();
            let surface: &str = token.surface.as_ref();
            out.push(TokenInfo {
                surface: surface.to_owned(),
                reading,
                pos,
                byte_start: token.byte_start,
                byte_end: token.byte_end,
            });
        }
        out
    }
}

impl Readings for Japanese {
    fn for_search(&self, text: &str) -> String {
        self.reading_for_search(text)
    }

    /// A text without a single kana may be Chinese, so it needs to say that it is Japanese.
    fn annotate(&self, doc: &mut LyricsDoc) {
        let said = doc
            .lang
            .as_deref()
            .map(|lang| lang.split(['-', '_']).next().unwrap_or(lang));
        let japanese = match said {
            Some(lang) if !lang.is_empty() => lang.eq_ignore_ascii_case("ja"),
            _ => doc.lines.iter().any(|line| line.text.chars().any(is_kana)),
        };
        if !japanese {
            return;
        }
        for line in &mut doc.lines {
            if !line.text.chars().any(|c| is_kana(c) || is_kanji(c)) {
                continue;
            }
            if line.ruby.is_empty() {
                line.ruby = self.ruby(&line.text);
            }
            if line.romanized.as_deref().is_none_or(str::is_empty) {
                line.romanized = Some(self.romaji(&line.text));
            }
        }
    }
}

struct TokenInfo {
    surface: String,
    reading: String,
    pos: String,
    byte_start: usize,
    byte_end: usize,
}

fn token_romaji(surface: &str, reading: &str, pos: &str) -> String {
    if !is_known_reading(surface, reading) {
        return surface.to_owned();
    }
    if is_particle(pos)
        && let Some(romaji) = particle_romaji(&to_hiragana(surface))
    {
        return romaji.to_owned();
    }
    romanize_kana(reading, is_particle(pos))
}

fn is_known_reading(surface: &str, reading: &str) -> bool {
    if reading.is_empty() || reading == "*" || reading == "UNK" {
        return false;
    }
    if !reading.chars().any(is_kana) {
        return false;
    }
    !(surface.chars().any(is_kanji) && reading == surface)
}

fn is_particle(pos: &str) -> bool {
    pos.starts_with("助詞")
}

fn is_word_like(c: char) -> bool {
    is_kana(c) || is_kanji(c) || c.is_alphanumeric()
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

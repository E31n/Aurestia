//! Japanese readings: furigana over kanji and Hepburn romaji.

// Reading exceptions adapted from sympHH (Ichi-Kawaii, GPL-3.0-only). See NOTICE.md.
mod align;
mod annotate;
mod dict;
mod kana;

pub use align::{RubySpan, align_reading};
pub use annotate::annotate_kana;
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
use crate::detect::{Lang, detect};

/// Japanese readings backed by Lindera IPADIC or SudachiDict.
pub struct Japanese {
    segmenter: Segmenter,
    sudachi: bool,
}

impl Japanese {
    /// Loads the dictionary and prepares the segmenter.
    pub fn load(dict: DictSource) -> Result<Self, CoreError> {
        let dictionary = load_dictionary(dict)?;
        let sudachi = dictionary.metadata.name.to_ascii_lowercase().contains("sudachi");
        let segmenter = Segmenter::new(Mode::Normal, dictionary, None);
        Ok(Self { segmenter, sudachi })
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
        let tokens = self.tokens(line);
        for (index, token) in tokens.iter().enumerate() {
            if token.byte_start > cursor {
                out.push_str(&line[cursor..token.byte_start]);
            }
            let surface: &str = token.surface.as_ref();
            let word_like = surface.chars().any(is_word_like);
            if word_like
                && last_word_like
                && token.byte_start == cursor
                && !joins(
                    index.checked_sub(1).and_then(|i| tokens.get(i)),
                    token,
                    tokens.get(index + 1).filter(|next| next.byte_start == token.byte_end),
                )
            {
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
        let mut result = Vec::new();
        let mut start = 0;
        let paired = line.contains("此方");
        for (at, ch) in line.char_indices() {
            if at < start {
                continue;
            }
            if ch.is_ascii_punctuation() {
                // Lindera can read symbols as part of a noun. Leave a gap so romaji
                // copies the mark verbatim and ruby keeps the original byte offsets.
                self.segment(&line[start..at], start, &mut result);
                start = at + ch.len_utf8();
            } else if let Some((surface, reading)) = correction(&line[at..], paired) {
                self.segment(&line[start..at], start, &mut result);
                start = at + surface.len();
                result.push(TokenInfo {
                    surface: surface.into(),
                    reading: reading.into(),
                    pos: String::new(),
                    kind: String::new(),
                    byte_start: at,
                    byte_end: start,
                });
            }
        }
        self.segment(&line[start..], start, &mut result);
        result
    }

    fn segment(&self, line: &str, offset: usize, result: &mut Vec<TokenInfo>) {
        if line.is_empty() {
            return;
        }
        let Ok(tokens) = self.segmenter.segment(Cow::Borrowed(line)) else {
            return;
        };
        let mut out: Vec<TokenInfo> = Vec::with_capacity(tokens.len());
        for mut token in tokens {
            let pos = token.get_detail(usize::from(self.sudachi)).unwrap_or("").to_owned();
            let kind = token.get_detail(1 + usize::from(self.sudachi)).unwrap_or("").to_owned();
            let mut reading = token.get_detail(7).unwrap_or("").to_owned();
            if self.sudachi {
                let next = &line[token.byte_end..];
                if let Some(fixed) = sudachi_reading(token.surface.as_ref(), &reading, next) {
                    fixed.clone_into(&mut reading);
                } else if token.surface.starts_with('瞬') && reading.starts_with("シバタタ") {
                    reading = reading.replacen("シバタタ", "マタタ", 1);
                } else if token.surface.starts_with('集') && reading.starts_with("スダ") {
                    reading = reading.replacen("スダ", "ツド", 1);
                }
            }
            if token.surface == "間"
                && reading == "マ"
                && out.last().is_some_and(|previous| {
                    previous.surface == "の"
                        || (previous.surface != "ぬ" && matches!(previous.pos.as_str(), "動詞" | "形容詞" | "助動詞"))
                })
            {
                "アイダ".clone_into(&mut reading);
            }
            let surface: &str = token.surface.as_ref();
            if let Some(before) = out.last_mut().filter(|before| before.byte_end == token.byte_start)
                && let Some(together) = people(&before.surface, surface)
            {
                before.surface.push_str(surface);
                together.clone_into(&mut before.reading);
                before.byte_end = token.byte_end;
                continue;
            }
            out.push(TokenInfo {
                surface: surface.to_owned(),
                reading,
                pos,
                kind,
                byte_start: token.byte_start,
                byte_end: token.byte_end,
            });
        }
        for mut token in out {
            token.byte_start += offset;
            token.byte_end += offset;
            result.push(token);
        }
    }
}

// Match whole inflected forms before segmentation so split and unknown words
// have the same ruby spans, regardless of the dictionary's token boundaries.
fn correction(rest: &str, paired: bool) -> Option<(&'static str, &'static str)> {
    if rest.starts_with("彼方") {
        return Some(("彼方", if paired { "あちら" } else { "かなた" }));
    }
    const WORDS: &[(&str, &str)] = &[
        ("其方", "そちら"),
        ("其処", "そこ"),
        ("此奴", "こいつ"),
        ("其奴", "そいつ"),
        ("此度", "こたび"),
        ("此岸", "しがん"),
        ("屹度", "きっと"),
        ("檸檬", "れもん"),
        ("其れ", "それ"),
        ("煌めく", "きらめく"),
        ("歎く", "なげく"),
        ("偶に", "たまに"),
        ("溢す", "こぼす"),
        ("癒す", "いやす"),
        ("癒える", "いえる"),
        ("この間", "このあいだ"),
        ("その間", "そのあいだ"),
        ("此方", "こちら"),
        ("此れ", "これ"),
        ("遙か", "はるか"),
        ("倖せ", "しあわせ"),
        ("所謂", "いわゆる"),
        ("或る", "ある"),
        ("兎に角", "とにかく"),
        ("貴女", "あなた"),
        ("嗤う", "わらう"),
        ("嗤って", "わらって"),
        ("嗤った", "わらった"),
        ("嗤わない", "わらわない"),
        ("嗤い", "わらい"),
        ("嗤えば", "わらえば"),
        ("嗤え", "わらえ"),
        ("嗤おう", "わらおう"),
        ("嗤われた", "わらわれた"),
        ("嗤われる", "わらわれる"),
        ("彷徨いた", "うろついた"),
        ("彷徨いて", "うろついて"),
        ("彷徨う", "さまよう"),
        ("彷徨って", "さまよって"),
        ("彷徨った", "さまよった"),
        ("彷徨わない", "さまよわない"),
        ("彷徨い", "さまよい"),
        ("彷徨えば", "さまよえば"),
        ("彷徨おう", "さまよおう"),
        ("彷徨え", "さまよえ"),
        ("彷徨わず", "さまよわず"),
        ("彷徨わぬ", "さまよわぬ"),
        ("彷徨わなかった", "さまよわなかった"),
    ];
    WORDS.iter().copied().find(|(word, _)| rest.starts_with(word))
}

impl Readings for Japanese {
    fn for_search(&self, text: &str) -> String {
        self.reading_for_search(text)
    }

    fn annotate(&self, doc: &mut LyricsDoc) {
        for (lang, line) in detect(doc).into_iter().zip(&mut doc.lines) {
            if lang == Lang::Ja {
                self.annotate_line(line);
            }
        }
    }
}

struct TokenInfo {
    surface: String,
    reading: String,
    pos: String,
    kind: String,
    byte_start: usize,
    byte_end: usize,
}

/// The dictionary takes 一人 and 二人 apart, but one and two people are words of their own.
fn people(number: &str, counter: &str) -> Option<&'static str> {
    match (number, counter) {
        ("一", "人") => Some("ヒトリ"),
        ("二", "人") => Some("フタリ"),
        _ => None,
    }
}

fn token_romaji(surface: &str, reading: &str, pos: &str) -> String {
    if !is_known_reading(surface, reading) {
        if surface.chars().any(is_kana) && !surface.chars().any(is_kanji) {
            return romanize_kana(surface, is_particle(pos));
        }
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

fn sudachi_reading(word: &str, reading: &str, next: &str) -> Option<&'static str> {
    match (word, reading) {
        ("私", "ワタクシ") => Some("ワタシ"),
        ("明日", "アス") => Some("アシタ"),
        ("身体", "シンタイ") => Some("カラダ"),
        ("灯火", "トウカ") => Some("トモシビ"),
        ("欠片", "ケッペン") => Some("カケラ"),
        ("鏡", "キョウ") => Some("カガミ"),
        ("形", "ガタ") => Some("カタチ"),
        ("悪", "ワル") => Some("アク"),
        ("翔", "ショウ") if next.starts_with(['て', 'け', 'る', 'っ']) => Some("カケ"),
        ("何", "ナン")
            if !next.starts_with([
                'で', 'だ', 'と', 'の', 'て', '度', '回', '人', '年', '日', '時', '分', '枚', '本', '個', '歳',
            ]) && !next.starts_with("なら") =>
        {
            Some("ナニ")
        }
        _ => None,
    }
}

/// Verb endings stay with their stem. In particular, the case particle で
/// (transport) and conjunction けど start no auxiliary verb chain.
fn joins(previous: Option<&TokenInfo>, word: &TokenInfo, next: Option<&TokenInfo>) -> bool {
    let Some(previous) = previous else { return false };
    match word.surface.as_str() {
        "じゃ" => return false,
        "だ" if next.is_some_and(|n| n.surface == "って") => return false,
        "って" if previous.surface == "だ" => return true,
        "て" if previous.surface == "翔" => return true,
        "鏡" | "形" | "悪" if matches!(word.reading.as_str(), "カガミ" | "カタチ" | "アク") => return false,
        _ => {}
    }
    if matches!(word.pos.as_str(), "動詞" | "形容詞") && matches!(word.kind.as_str(), "非自立可能" | "非自立")
    {
        return previous.surface == "じゃ"
            || (previous.kind == "接続助詞" && matches!(previous.surface.as_str(), "て" | "で" | "ば"));
    }
    (word.pos == "助動詞" && word.surface != "で" && word.reading != "デス")
        || word.pos == "接尾辞"
        || matches!(word.kind.as_str(), "接続助詞" | "接尾")
}

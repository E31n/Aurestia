//! Choose the reading language of each line before adding any readings.

use au_contracts::lyrics::{LyricLine, LyricsDoc};

use crate::{ko, zh};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Ja,
    Zh,
    Ko,
    Other,
}

/// Standalone titles have no song language to disambiguate Han.
pub fn language(text: &str) -> Lang {
    let mut lang = Lang::Other;
    for ch in text.chars() {
        match ch as u32 {
            0x3041..=0x309f | 0x30a1..=0x30fa | 0x30fc..=0x30ff | 0x31f0..=0x31ff | 0xff66..=0xff9f => {
                return Lang::Ja;
            }
            0xac00..=0xd7a3 | 0x1100..=0x1112 => lang = Lang::Ko,
            0x3005..=0x3007
            | 0x3400..=0x4dbf
            | 0x4e00..=0x9fff
            | 0xf900..=0xfaff
            | 0x20000..=0x2fa1f
            | 0x30000..=0x3347f
                if lang == Lang::Other =>
            {
                lang = Lang::Zh
            }
            _ => {}
        }
    }
    lang
}

fn tagged(lang: &str) -> Option<Lang> {
    match lang.trim().split(['-', '_']).next()?.to_ascii_lowercase().as_str() {
        "ja" | "jpn" => Some(Lang::Ja),
        "zh" | "zho" | "chi" | "cmn" => Some(Lang::Zh),
        "ko" | "kor" => Some(Lang::Ko),
        _ => None,
    }
}

/// Tags resolve ambiguous Han. Without a tag, count lines, ignoring other scripts.
/// On ties favor explicit kana or Hangul over the default Han reading.
pub fn detect(doc: &LyricsDoc) -> Vec<Lang> {
    let mut lines: Vec<_> = doc
        .lines
        .iter()
        .map(|line| match language(&line.text) {
            // Kanji-only text can still carry explicit Japanese pronunciation.
            Lang::Zh if line.ruby.iter().any(|ruby| language(&ruby.reading) == Lang::Ja) => Lang::Ja,
            lang => lang,
        })
        .collect();
    let song = doc.lang.as_deref().and_then(tagged).unwrap_or_else(|| {
        let count = |lang| lines.iter().filter(|&&candidate| candidate == lang).count();
        let ja = count(Lang::Ja);
        let ko = count(Lang::Ko);
        let zh = count(Lang::Zh);
        if ja > 0 && ja >= ko && ja >= zh {
            Lang::Ja
        } else if ko > 0 && ko >= zh {
            Lang::Ko
        } else {
            Lang::Zh
        }
    });
    for lang in &mut lines {
        if *lang == Lang::Zh {
            *lang = song;
        }
    }
    lines
}

/// Use the same per-line decision as annotation, including untagged LRC and
/// Han-only lines in a Japanese song. Another line may already have a reading.
pub fn needs_japanese_reading(doc: &LyricsDoc) -> bool {
    detect(doc)
        .into_iter()
        .zip(&doc.lines)
        .any(|(lang, line)| lang == Lang::Ja && line.romanized.as_deref().is_none_or(|value| value.trim().is_empty()))
}

/// Japanese may need ruby even when a romanization was supplied. Its dictionary
/// is optional and only the caller knows how to load it.
pub fn annotate(doc: &mut LyricsDoc, mut japanese: impl FnMut(&mut LyricLine)) {
    for (lang, line) in detect(doc).into_iter().zip(&mut doc.lines) {
        if lang == Lang::Ja {
            japanese(line);
            continue;
        }
        if line.romanized.as_deref().is_some_and(|value| !value.trim().is_empty()) {
            continue;
        }
        let reading = match lang {
            Lang::Zh => zh::pinyin(&line.text),
            Lang::Ko => ko::romaja(&line.text),
            _ => continue,
        };
        // There may be no pronounceable syllables, e.g. Hanja in a Korean song.
        if reading != line.text {
            line.romanized = Some(reading);
        }
    }
}

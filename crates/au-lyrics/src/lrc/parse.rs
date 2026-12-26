//! Reading plain, simple and enhanced LRC.

use au_contracts::lyrics::{LyricLine, LyricWord, LyricsDoc, LyricsOrigin, SyncLevel, Voice};

use super::script::scripts_differ;
use super::time::{parse_offset, parse_time_tag};

const MAX_MISSING_END_MS: u32 = 10_000;

/// Reads plain text, simple LRC and enhanced LRC into a document.
///
/// Timestamps are shifted by the file's `[offset]` tag. Enhanced `<mm:ss.xx>`
/// tags become timed words; lines with the same timestamp but different scripts
/// become a main line and its translation.
pub fn parse_lrc(body: &str) -> LyricsDoc {
    let body = body.strip_prefix('\u{feff}').unwrap_or(body);
    let mut meta = Metadata::default();
    let mut timed: Vec<TimedLine> = Vec::new();
    // A small file can repeat a large suffix thousands of times on one line.
    let mut repeat_budget = 16 * 1024 * 1024_usize;
    let mut plain: Vec<String> = Vec::new();

    for raw in body.split(['\n', '\r']) {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some((key, value)) = metadata_tag(line) {
            meta.read(key, value);
            continue;
        }
        if let Some((stamps, suffix)) = split_stamps(line) {
            let Some((&first, repeats)) = stamps.split_first() else {
                continue;
            };
            let index = timed.len();
            let original = build_line(first, suffix);
            let cost = size_of::<TimedLine>() + original.text.len() + std::mem::size_of_val(original.words.as_slice());
            timed.push(original);
            for &stamp in repeats {
                let Some(left) = repeat_budget.checked_sub(cost) else {
                    break;
                };
                repeat_budget = left;
                // Enhanced stamps are absolute times for the first occurrence.
                let mut repeated = timed[index].clone();
                shift_line(&mut repeated, i64::from(first) - i64::from(stamp));
                timed.push(repeated);
            }
        } else {
            plain.push(line.to_owned());
        }
    }

    if timed.is_empty() {
        let lines = plain
            .into_iter()
            .map(|text| LyricLine {
                start_ms: 0,
                end_ms: 0,
                text,
                words: Vec::new(),
                voice: Voice::Main,
                ruby: Vec::new(),
                romanized: None,
                translation: None,
            })
            .collect();
        return LyricsDoc {
            origin: LyricsOrigin::Embedded,
            sync: SyncLevel::None,
            lang: meta.lang,
            lines,
            credits: meta.credits,
        };
    }

    let offset = meta.offset.unwrap_or(0);
    for line in &mut timed {
        shift_line(line, offset);
    }
    timed.sort_by_key(|line| line.start_ms);

    let mut paired: Vec<TimedLine> = Vec::with_capacity(timed.len());
    let mut iter = timed.into_iter().peekable();
    while let Some(mut line) = iter.next() {
        let pairs = iter
            .peek()
            .is_some_and(|next| next.start_ms == line.start_ms && scripts_differ(&line.text, &next.text));
        if pairs && let Some(next) = iter.next() {
            if line.words.is_empty() && !next.words.is_empty() {
                let translation = line.text;
                let translation_end = line.explicit_end_ms;
                let mut main = next;
                main.translation = Some(translation);
                if main.explicit_end_ms.is_none() {
                    main.explicit_end_ms = translation_end;
                }
                paired.push(main);
                continue;
            }
            if line.explicit_end_ms.is_none() {
                line.explicit_end_ms = next.explicit_end_ms;
            }
            line.translation = Some(next.text);
        }
        paired.push(line);
    }

    let mut lines: Vec<LyricLine> = Vec::with_capacity(paired.len());
    let mut iter = paired.into_iter().peekable();
    while let Some(mut line) = iter.next() {
        let start = line.start_ms;
        let next_start = iter.peek().map(|next| next.start_ms);
        let capped_end = start.saturating_add(MAX_MISSING_END_MS);
        let missing_end = next_start.map_or(capped_end, |next| next.min(capped_end));
        let end = match line.explicit_end_ms {
            Some(explicit) if explicit > start => match next_start {
                Some(next) => explicit.min(next),
                None => explicit,
            },
            _ => missing_end,
        }
        .max(start);

        let open_last = line.open_last_word;
        let word_count = line.words.len();
        let mut previous_start = start;
        for (index, word) in line.words.iter_mut().enumerate() {
            let word_start = word.start_ms.clamp(start, end).max(previous_start);
            previous_start = word_start;
            let word_end = if open_last && index + 1 == word_count {
                end
            } else {
                word.end_ms.max(word_start).min(end)
            };
            word.start_ms = word_start;
            word.end_ms = word_end;
        }

        lines.push(LyricLine {
            start_ms: start,
            end_ms: end,
            text: line.text,
            words: line.words,
            voice: Voice::Main,
            ruby: Vec::new(),
            romanized: None,
            translation: line.translation,
        });
    }

    let sync = if lines.iter().any(|line| !line.words.is_empty()) {
        SyncLevel::Word
    } else {
        SyncLevel::Line
    };

    LyricsDoc {
        origin: LyricsOrigin::Embedded,
        sync,
        lang: meta.lang,
        lines,
        credits: meta.credits,
    }
}

#[derive(Default)]
struct Metadata {
    offset: Option<i64>,
    lang: Option<String>,
    credits: Vec<String>,
}

impl Metadata {
    fn read(&mut self, key: &str, value: &str) {
        let key = key.to_ascii_lowercase();
        match key.as_str() {
            "offset" => self.offset = parse_offset(value).or(self.offset),
            "lang" | "language" | "la" if !value.is_empty() => self.lang = Some(value.to_owned()),
            "by" | "au" if !value.is_empty() => self.credits.push(value.to_owned()),
            _ => {}
        }
    }
}

#[derive(Clone)]
struct TimedLine {
    start_ms: u32,
    text: String,
    words: Vec<LyricWord>,
    open_last_word: bool,
    explicit_end_ms: Option<u32>,
    translation: Option<String>,
}

struct ParsedContent {
    text: String,
    words: Vec<LyricWord>,
    open_last_word: bool,
    explicit_end_ms: Option<u32>,
}

fn metadata_tag(line: &str) -> Option<(&str, &str)> {
    let inner = line.strip_prefix('[')?;
    let close = inner.find(']')?;
    let tag = &inner[..close];
    if parse_time_tag(tag).is_some() {
        return None;
    }
    let (key, value) = tag.split_once(':')?;
    let key = key.trim();
    if !is_metadata_key(key) {
        return None;
    }
    Some((key, value.trim()))
}

fn is_metadata_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "offset"
            | "ti"
            | "ar"
            | "al"
            | "au"
            | "by"
            | "re"
            | "ve"
            | "length"
            | "tool"
            | "la"
            | "lang"
            | "language"
            | "id"
            | "total"
            | "sign"
            | "qq"
            | "kana"
    )
}

fn split_stamps(line: &str) -> Option<(Vec<u32>, &str)> {
    let (first, mut rest) = take_time_tag(line)?;
    let mut stamps = vec![first];
    loop {
        let trimmed = rest.trim_start();
        let Some((stamp, after)) = take_time_tag(trimmed) else {
            break;
        };
        stamps.push(stamp);
        rest = after;
    }
    Some((stamps, rest))
}

fn take_time_tag(text: &str) -> Option<(u32, &str)> {
    let inner = text.strip_prefix('[')?;
    let close = inner.find(']')?;
    let stamp = parse_time_tag(&inner[..close])?;
    Some((stamp, &inner[close + 1..]))
}

fn build_line(stamp: u32, suffix: &str) -> TimedLine {
    let content = parse_content(suffix, stamp);
    TimedLine {
        start_ms: stamp,
        text: content.text,
        words: content.words,
        open_last_word: content.open_last_word,
        explicit_end_ms: content.explicit_end_ms,
        translation: None,
    }
}

fn parse_content(suffix: &str, line_start: u32) -> ParsedContent {
    let source = suffix.trim();
    if source.is_empty() {
        return ParsedContent {
            text: String::new(),
            words: Vec::new(),
            open_last_word: false,
            explicit_end_ms: None,
        };
    }

    let mut text = String::with_capacity(source.len());
    let mut words: Vec<LyricWord> = Vec::new();
    let mut chunk_start = 0usize;
    let mut word_start = line_start;
    let mut search_from = 0usize;
    let mut last_tag = None;
    let mut had_tag = false;

    while let Some(relative) = source[search_from..].find('<') {
        let open = search_from + relative;
        let Some(close_relative) = source[open + 1..].find('>') else {
            break;
        };
        let close = open + 1 + close_relative;
        let inner = &source[open + 1..close];
        if let Some(tag_time) = parse_time_tag(inner) {
            let chunk = &source[chunk_start..open];
            if !chunk.is_empty() {
                let from = text_len(&text);
                text.push_str(chunk);
                let to = text_len(&text);
                words.push(LyricWord {
                    start_ms: word_start,
                    end_ms: tag_time,
                    from,
                    to,
                });
            }
            word_start = tag_time;
            chunk_start = close + 1;
            search_from = close + 1;
            last_tag = Some(tag_time);
            had_tag = true;
        } else {
            search_from = open + 1;
        }
    }

    if !had_tag {
        return ParsedContent {
            text: source.to_owned(),
            words: Vec::new(),
            open_last_word: false,
            explicit_end_ms: None,
        };
    }

    let mut open_last_word = false;
    if chunk_start < source.len() {
        let chunk = &source[chunk_start..];
        let from = text_len(&text);
        text.push_str(chunk);
        let to = text_len(&text);
        words.push(LyricWord {
            start_ms: word_start,
            end_ms: word_start,
            from,
            to,
        });
        open_last_word = true;
    }
    let explicit_end_ms = if open_last_word { None } else { last_tag };
    ParsedContent {
        text,
        words,
        open_last_word,
        explicit_end_ms,
    }
}

fn text_len(text: &str) -> u32 {
    u32::try_from(text.len()).unwrap_or(u32::MAX)
}

fn shift_line(line: &mut TimedLine, offset: i64) {
    line.start_ms = shift_time(line.start_ms, offset);
    line.explicit_end_ms = line.explicit_end_ms.map(|time| shift_time(time, offset));
    for word in &mut line.words {
        word.start_ms = shift_time(word.start_ms, offset);
        word.end_ms = shift_time(word.end_ms, offset);
    }
}

fn shift_time(raw: u32, offset: i64) -> u32 {
    let shifted = i64::from(raw).saturating_sub(offset).clamp(0, i64::from(u32::MAX));
    u32::try_from(shifted).unwrap_or(u32::MAX)
}

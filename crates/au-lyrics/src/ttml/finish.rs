//! Settling TTML drafts into the shared lyric document shape.

use au_contracts::lyrics::{LyricLine, LyricWord, LyricsDoc, LyricsOrigin, Ruby, SyncLevel, Voice};

use super::content::{ContentBuilder, DraftLine, DraftRuby, DraftWord};

const MAX_MISSING_END_MS: u32 = 10_000;

pub(super) fn finish_trimmed(
    mut builder: ContentBuilder,
    start_ms: Option<u32>,
    end_ms: Option<u32>,
    voice: Voice,
    translation: Option<String>,
    romanized: Option<String>,
) -> DraftLine {
    trim_builder(&mut builder);
    DraftLine {
        text: builder.text,
        words: builder.words,
        ruby: builder.ruby,
        start_ms,
        end_ms,
        voice,
        translation: non_empty(translation),
        romanized: non_empty(romanized),
    }
}

pub(super) fn finalize(mut drafts: Vec<DraftLine>, lang: Option<String>) -> LyricsDoc {
    let any_timing = drafts
        .iter()
        .any(|line| line.start_ms.is_some() || line.end_ms.is_some() || !line.words.is_empty());
    drafts.sort_by_key(|line| line.start_ms.unwrap_or(0));
    let starts: Vec<u32> = drafts.iter().map(|line| line.start_ms.unwrap_or(0)).collect();
    let mut lines = Vec::with_capacity(drafts.len());
    for (index, draft) in drafts.into_iter().enumerate() {
        let start = starts[index];
        let end = if any_timing {
            match draft.end_ms {
                Some(explicit) => explicit.max(start),
                None => {
                    let cap = start.saturating_add(MAX_MISSING_END_MS);
                    match starts.get(index + 1) {
                        Some(&next) => next.max(start).min(cap),
                        None => cap,
                    }
                }
            }
        } else {
            0
        };
        let text_len = draft.text.len();
        let words = finalize_words(draft.words, text_len, start, end);
        let ruby = finalize_ruby(draft.ruby, text_len);
        lines.push(LyricLine {
            start_ms: start,
            end_ms: end,
            text: draft.text,
            words,
            voice: draft.voice,
            ruby,
            romanized: draft.romanized,
            translation: draft.translation,
        });
    }
    let sync = if lines.iter().any(|line| !line.words.is_empty()) {
        SyncLevel::Word
    } else if any_timing {
        SyncLevel::Line
    } else {
        SyncLevel::None
    };
    LyricsDoc {
        origin: LyricsOrigin::Embedded,
        sync,
        lang,
        lines,
        credits: Vec::new(),
    }
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.trim().is_empty())
}

fn trim_builder(builder: &mut ContentBuilder) {
    let text_len = builder.text.len();
    let trimmed_start = builder.text.trim_start_matches(' ').len();
    let start = text_len - trimmed_start;
    let end = builder.text.trim_end_matches(' ').len();
    if start == 0 && end == text_len {
        return;
    }
    if start >= end {
        builder.text.clear();
        builder.words.clear();
        builder.ruby.clear();
        return;
    }
    let trimmed = builder.text[start..end].to_owned();
    let length = trimmed.len();
    for word in &mut builder.words {
        word.from = word.from.saturating_sub(start).min(length);
        word.to = word.to.saturating_sub(start).min(length);
    }
    builder.words.retain(|word| word.from < word.to);
    for ruby in &mut builder.ruby {
        ruby.from = ruby.from.saturating_sub(start).min(length);
        ruby.to = ruby.to.saturating_sub(start).min(length);
    }
    builder.ruby.retain(|ruby| ruby.from < ruby.to);
    builder.text = trimmed;
}

fn finalize_words(mut words: Vec<DraftWord>, text_len: usize, start: u32, end: u32) -> Vec<LyricWord> {
    let mut cursor = start;
    for word in &mut words {
        if let Some(word_start) = word.start_ms {
            cursor = cursor.max(word_start);
        } else {
            word.start_ms = Some(cursor);
        }
        if let Some(word_end) = word.end_ms {
            cursor = cursor.max(word_end);
        }
    }
    let mut next_start = end;
    for word in words.iter_mut().rev() {
        if word.end_ms.is_none() {
            word.end_ms = Some(next_start);
        }
        if let Some(word_start) = word.start_ms {
            next_start = word_start;
        }
    }
    words.sort_by_key(|word| word.start_ms.unwrap_or(start));
    let mut previous_start = start;
    let mut finished = Vec::with_capacity(words.len());
    for word in words {
        let from = word.from.min(text_len);
        let to = word.to.min(text_len);
        if from >= to {
            continue;
        }
        let word_start = word.start_ms.unwrap_or(start).clamp(start, end).max(previous_start);
        previous_start = word_start;
        let word_end = word.end_ms.unwrap_or(word_start).max(word_start).min(end);
        finished.push(LyricWord {
            start_ms: word_start,
            end_ms: word_end,
            from: to_u32(from),
            to: to_u32(to),
        });
    }
    finished
}

fn finalize_ruby(rubies: Vec<DraftRuby>, text_len: usize) -> Vec<Ruby> {
    rubies
        .into_iter()
        .filter_map(|ruby| {
            let from = ruby.from.min(text_len);
            let to = ruby.to.min(text_len);
            if from >= to || ruby.reading.is_empty() {
                return None;
            }
            Some(Ruby {
                from: to_u32(from),
                to: to_u32(to),
                reading: ruby.reading,
            })
        })
        .collect()
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

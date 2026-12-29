use std::cmp::Ordering;
use std::sync::Arc;

use au_contracts::lyrics::{Cursor, LyricLine, LyricWord, LyricsDoc, LyricsOrigin, SyncLevel, Voice};
use au_lyrics::timing::{Timing, retime};
use proptest::prelude::*;

fn cursor_order(left: &Cursor, right: &Cursor) -> Ordering {
    left.line
        .cmp(&right.line)
        .then_with(|| left.word.cmp(&right.word))
        .then_with(|| left.word_progress.total_cmp(&right.word_progress))
}

fn line_strategy() -> impl Strategy<Value = LyricLine> {
    (0u32..60_000, prop::collection::vec((0u32..4_000, 0u32..1_000), 0..5)).prop_map(|(start_ms, mut raw_words)| {
        raw_words.sort_by_key(|&(offset, _)| offset);
        let words = raw_words
            .into_iter()
            .map(|(offset, duration)| {
                let start = start_ms.saturating_add(offset);
                LyricWord {
                    start_ms: start,
                    end_ms: start.saturating_add(duration),
                    from: 0,
                    to: 0,
                }
            })
            .collect();
        LyricLine {
            start_ms,
            end_ms: start_ms,
            text: String::new(),
            words,
            voice: Voice::Main,
            ruby: Vec::new(),
            romanized: None,
            translation: None,
        }
    })
}

fn doc_strategy() -> impl Strategy<Value = LyricsDoc> {
    prop::collection::vec(line_strategy(), 0..12).prop_map(|mut lines| {
        lines.sort_by_key(|line| line.start_ms);
        for index in 0..lines.len() {
            let start = lines[index].start_ms;
            let capped_end = start.saturating_add(10_000);
            let next_start = lines.get(index + 1).map(|line| line.start_ms);
            let end = next_start.map_or(capped_end, |next| next.min(capped_end)).max(start);
            lines[index].end_ms = end;
        }
        let sync = if lines.iter().any(|line| !line.words.is_empty()) {
            SyncLevel::Word
        } else {
            SyncLevel::Line
        };
        LyricsDoc {
            origin: LyricsOrigin::Embedded,
            sync,
            lang: None,
            lines,
            credits: Vec::new(),
        }
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    #[test]
    fn cursor_is_monotone(
        doc in doc_strategy(),
        offset_ms in -5_000i32..=5_000,
        t1 in 0u32..80_000,
        t2 in 0u32..80_000,
    ) {
        let timing = Timing::new(Arc::new(doc), offset_ms);
        let (early, late) = if t1 <= t2 { (t1, t2) } else { (t2, t1) };
        let early_cursor = timing.at(early);
        let late_cursor = timing.at(late);
        prop_assert!(
            cursor_order(&early_cursor, &late_cursor) != Ordering::Greater,
            "at({}) = {:?}, at({}) = {:?}, offset {}",
            early,
            early_cursor,
            late,
            late_cursor,
            offset_ms
        );
        if let Some(next) = timing.next_change(early) {
            prop_assert!(next > early, "next_change({}) = {}", early, next);
            prop_assert_ne!(timing.at(next), early_cursor);
            if next > early + 1 {
                let before = timing.at(next - 1);
                prop_assert_eq!((before.line, before.word), (early_cursor.line, early_cursor.word));
                prop_assert_eq!(timing.next_change(early + 1), Some(next));
            }
        }
    }
}

fn word_doc() -> LyricsDoc {
    LyricsDoc {
        origin: LyricsOrigin::Embedded,
        sync: SyncLevel::Word,
        lang: None,
        lines: vec![LyricLine {
            start_ms: 1_000,
            end_ms: 3_000,
            text: "la la".to_owned(),
            words: vec![
                LyricWord {
                    start_ms: 1_000,
                    end_ms: 2_000,
                    from: 0,
                    to: 2,
                },
                LyricWord {
                    start_ms: 2_000,
                    end_ms: 3_000,
                    from: 3,
                    to: 5,
                },
            ],
            voice: Voice::Main,
            ruby: Vec::new(),
            romanized: None,
            translation: None,
        }],
        credits: Vec::new(),
    }
}

#[cfg(feature = "finder")]
#[test]
fn timing_keys_distinguish_source_language_and_edited_word_times() {
    use au_lyrics::pipeline::timing_key;
    let original = word_doc();
    let key = timing_key(&original).unwrap();
    let mut other = original.clone();
    other.origin = LyricsOrigin::Sidecar;
    assert_ne!(timing_key(&other).unwrap(), key);
    other = original.clone();
    other.lang = Some("en".into());
    assert_ne!(timing_key(&other).unwrap(), key);
    other = original;
    other.lines[0].words[1].start_ms += 10;
    assert_ne!(timing_key(&other).unwrap(), key);
    other.sync = SyncLevel::None;
    assert!(timing_key(&other).is_none());
}

#[test]
fn drift_scales_endpoints_before_applying_offset_and_always_uses_source_times() {
    let original = word_doc();
    let mut adjusted = original.clone();
    retime(&mut adjusted, &original, 25);
    let line = &adjusted.lines[0];
    assert_eq!((line.start_ms, line.end_ms), (800, 2_400));
    assert_eq!((line.words[1].start_ms, line.words[1].end_ms), (1_600, 2_400));
    let timing = Timing::new(Arc::new(adjusted.clone()), 100);
    assert_eq!(timing.next_change(0), Some(700));
    assert_eq!(timing.at(1_100).word_progress, 0.5);
    assert_eq!(timing.at(1_500).word, Some(1));
    retime(&mut adjusted, &original, -50);
    assert_eq!(adjusted.lines[0].start_ms, 2_000);
    retime(&mut adjusted, &original, 0);
    assert_eq!(adjusted, original);
}

#[test]
fn drift_rounds_and_saturates_at_timestamp_limits() {
    let mut doc = word_doc();
    doc.lines[0].end_ms = u32::MAX;
    let mut adjusted = doc.clone();
    retime(&mut adjusted, &doc, i32::MAX);
    assert_eq!(adjusted.lines[0].start_ms, 667);
    retime(&mut adjusted, &doc, i32::MIN);
    assert_eq!(adjusted.lines[0].end_ms, u32::MAX);
}

#[test]
fn positive_offset_shows_lyrics_earlier() {
    let doc = Arc::new(word_doc());
    let earlier = Timing::new(Arc::clone(&doc), 500);
    assert_eq!(earlier.at(499).line, None);
    let start = earlier.at(500);
    assert_eq!(start.line, Some(0));
    assert_eq!(start.word, Some(0));
    assert_eq!(start.word_progress, 0.0);
    let middle = earlier.at(750);
    assert_eq!(middle.word, Some(0));
    assert_eq!(middle.word_progress, 0.25);
    assert_eq!(earlier.next_change(499), Some(500));
    let second = earlier.at(1_500);
    assert_eq!(second.word, Some(1));
    assert_eq!(second.word_progress, 0.0);
    assert_eq!(earlier.next_change(1_499), Some(1_500));

    let later = Timing::new(doc, -250);
    assert_eq!(later.at(1_249).line, None);
    assert_eq!(later.at(1_250).line, Some(0));
}

#[test]
fn unsynced_has_no_cursor() {
    let doc = LyricsDoc {
        origin: LyricsOrigin::Embedded,
        sync: SyncLevel::None,
        lang: None,
        lines: vec![LyricLine {
            start_ms: 0,
            end_ms: 0,
            text: "plain".to_owned(),
            words: Vec::new(),
            voice: Voice::Main,
            ruby: Vec::new(),
            romanized: None,
            translation: None,
        }],
        credits: Vec::new(),
    };
    let timing = Timing::new(Arc::new(doc), 0);
    assert_eq!(timing.at(0), Cursor::default());
    assert_eq!(timing.at(10_000), Cursor::default());
    assert_eq!(timing.next_change(0), None);
}

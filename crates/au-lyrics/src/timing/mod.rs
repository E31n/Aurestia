//! Which word is sung now.

use std::sync::Arc;

use au_contracts::audio::Span;
use au_contracts::lyrics::{Cursor, LyricLine, LyricsDoc, SyncLevel};

/// Recompute from the original stamps so rounding never accumulates across nudges.
/// Keep annotations and translations on the displayed copy. Offset stays in playback milliseconds.
pub fn retime(display: &mut LyricsDoc, source: &LyricsDoc, drift_percent: i32) {
    if source.sync == SyncLevel::None {
        return;
    }
    let speed = (100 + drift_percent.clamp(-50, 50)) as u64;
    let scale = |ms: u32| u32::try_from((u64::from(ms) * 100 + speed / 2) / speed).unwrap_or(u32::MAX);
    for (line, original) in display.lines.iter_mut().zip(&source.lines) {
        line.start_ms = scale(original.start_ms);
        line.end_ms = scale(original.end_ms);
        for (word, stamp) in line.words.iter_mut().zip(&original.words) {
            word.start_ms = scale(stamp.start_ms);
            word.end_ms = scale(stamp.end_ms);
        }
    }
}

/// A timing index over a lyrics document.
///
/// `offset_ms` shifts the lyrics like the user setting in the engine: a
/// positive value makes them appear earlier.
#[derive(Clone, Debug)]
pub struct Timing {
    doc: Arc<LyricsDoc>,
    offset_ms: i32,
}

impl Timing {
    pub fn new(doc: Arc<LyricsDoc>, offset_ms: i32) -> Self {
        Self { doc, offset_ms }
    }

    /// The line and word at `ms`, and how far through the word the song is.
    ///
    /// Binary searches the lines and their words; it does not allocate.
    pub fn at(&self, ms: u32) -> Cursor {
        if self.doc.sync == SyncLevel::None {
            return Cursor::default();
        }
        let threshold = i64::from(ms) + i64::from(self.offset_ms);
        let lines = &self.doc.lines;
        let line_pos = lines.partition_point(|line| i64::from(line.start_ms) <= threshold);
        if line_pos == 0 {
            return Cursor::default();
        }
        let line_index = line_pos - 1;
        let line = &lines[line_index];
        let line_field = line_index as u32;
        if self.doc.sync != SyncLevel::Word || line.words.is_empty() {
            return Cursor {
                line: Some(line_field),
                word: None,
                word_progress: 0.0,
            };
        }
        let word_pos = line.words.partition_point(|word| i64::from(word.start_ms) <= threshold);
        if word_pos == 0 {
            return Cursor {
                line: Some(line_field),
                word: None,
                word_progress: 0.0,
            };
        }
        let word_index = word_pos - 1;
        let word = &line.words[word_index];
        let start = i64::from(word.start_ms);
        let end = i64::from(word.end_ms);
        let word_progress = if end > start {
            (((threshold - start) as f64 / (end - start) as f64) as f32).clamp(0.0, 1.0)
        } else {
            1.0
        };
        Cursor {
            line: Some(line_field),
            word: Some(word_index as u32),
            word_progress,
        }
    }

    /// The next time after `ms` at which the active line or word changes.
    pub fn next_change(&self, ms: u32) -> Option<u32> {
        if self.doc.sync == SyncLevel::None {
            return None;
        }
        let threshold = i64::from(ms) + i64::from(self.offset_ms);
        let lines = &self.doc.lines;
        let line_pos = lines.partition_point(|line| i64::from(line.start_ms) <= threshold);
        let mut next = lines.get(line_pos).map(|line| i64::from(line.start_ms));
        if self.doc.sync == SyncLevel::Word
            && let Some(line) = line_pos.checked_sub(1).and_then(|index| lines.get(index))
        {
            let word_pos = line.words.partition_point(|word| i64::from(word.start_ms) <= threshold);
            if let Some(word) = line.words.get(word_pos) {
                let word_at = i64::from(word.start_ms);
                next = Some(match next {
                    Some(line_at) => line_at.min(word_at),
                    None => word_at,
                });
            }
        }
        let raw = next?;
        let effective = raw - i64::from(self.offset_ms);
        u32::try_from(effective).ok()
    }
}

/// Select from the first sung word through the last line, with a short lead-in.
/// Pass this span straight to `SetLoop`. Manual A–B marks get no extra padding.
pub fn loop_of_lines(first: &LyricLine, last: &LyricLine, duration_ms: u32) -> Span {
    let word = first.words.first().map_or(first.start_ms, |word| word.start_ms);
    Span {
        start_ms: word.saturating_sub(150),
        end_ms: last.end_ms.min(duration_ms),
    }
}

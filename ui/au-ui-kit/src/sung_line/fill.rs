//! Which share of each word is lit at a moment.

use au_contracts::lyrics::{Cursor, LyricLine};

/// What is lit of a line.
#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    /// How much of a line without words is lit: 0 or 1.
    pub whole: f32,
    /// How much of each word is lit, from 0 to 1.
    pub words: Vec<f32>,
}

/// The lit share of every word at `now`.
///
/// With reduced motion a word changes colour at once when it starts, instead of filling
/// from one end to the other.
pub fn shares(line: &LyricLine, now: Cursor, reduced_motion: bool) -> Fill {
    if now.line.is_none() {
        return Fill {
            whole: 0.0,
            words: vec![0.0; line.words.len()],
        };
    }
    if line.words.is_empty() {
        return Fill {
            whole: 1.0,
            words: Vec::new(),
        };
    }
    let mut words = vec![0.0; line.words.len()];
    let Some(current) = now.word.map(|word| word as usize) else {
        return Fill { whole: 0.0, words };
    };
    for (index, share) in words.iter_mut().enumerate() {
        if reduced_motion {
            if index <= current {
                *share = 1.0;
            }
        } else if index < current {
            *share = 1.0;
        } else if index == current {
            *share = if now.word_progress.is_finite() {
                now.word_progress.clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
    }
    Fill { whole: 0.0, words }
}

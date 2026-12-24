//! Finding the line of the chosen lyrics that matched.

use nucleo_matcher::Matcher;

use super::query::{Query, mask_of, normalize_text, score_haystack};
use crate::media::read_lines;

/// A line that matched: its text, when it is sung, and how well it fits. Without a line that has all the words, the one
/// with most of them, with a score of 0.
pub(super) type Found = (String, Option<u32>, u32);

pub(super) fn best_lyric_line(query: &Query, lines: &str, matcher: &mut Matcher) -> Option<Found> {
    let mut best_full: Option<Found> = None;
    let mut best_partial: Option<(usize, Found)> = None;
    for (start_ms, text) in read_lines(lines) {
        let normalized = normalize_text(text);
        if normalized.is_empty() {
            continue;
        }
        if let Some(score) = score_haystack(query, &normalized, &normalized, mask_of(&normalized), matcher) {
            if best_full.as_ref().is_none_or(|(_, _, best)| score > *best) {
                best_full = Some((text.to_owned(), start_ms, score));
            }
        } else if best_full.is_none() {
            let words = query
                .tokens
                .iter()
                .filter(|token| normalized.contains(token.text.as_str()))
                .count();
            if words > best_partial.as_ref().map_or(0, |(most, _)| *most) {
                best_partial = Some((words, (text.to_owned(), start_ms, 0)));
            }
        }
    }
    best_full.or_else(|| best_partial.map(|(_, line)| line))
}

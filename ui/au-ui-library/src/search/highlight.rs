//! The parts of a text that matched the search, drawn with the accent.

use std::ops::Range;

use au_ui_kit::Tokens;
use gpui_kit::{FontWeight, HighlightStyle, SharedString, StyledText};

pub(super) fn highlighted(text: &str, query: &str, tokens: &Tokens) -> StyledText {
    let style = HighlightStyle {
        color: Some(tokens.accent),
        background_color: Some(tokens.accent_soft),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..HighlightStyle::default()
    };
    let ranges = match_ranges(text, query);
    StyledText::new(SharedString::from(text.to_owned()))
        .with_highlights(ranges.into_iter().map(|range| (range, style)))
}

/// Every word of the query where it appears in the text, ignoring ASCII case.
fn match_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut found: Vec<Range<usize>> = Vec::new();
    for word in query.split_whitespace() {
        let pattern: Vec<char> = word.chars().collect();
        if pattern.is_empty() || pattern.len() > chars.len() {
            continue;
        }
        let mut index = 0;
        while index + pattern.len() <= chars.len() {
            let matches = pattern.iter().enumerate().all(|(offset, wanted)| {
                let given = chars[index + offset].1;
                if wanted.is_ascii() {
                    given.eq_ignore_ascii_case(wanted)
                } else {
                    given == *wanted
                }
            });
            if matches {
                let start = chars[index].0;
                let end = chars
                    .get(index + pattern.len())
                    .map_or(text.len(), |(at, _)| *at);
                found.push(start..end);
                index += pattern.len();
            } else {
                index += 1;
            }
        }
    }
    found.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in found {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            if range.end > last.end {
                last.end = range.end;
            }
        } else {
            merged.push(range);
        }
    }
    merged
}

//! Brackets, dashes and qualifier recognition.

use std::collections::BTreeSet;

use super::features::{feature_tail_from, find_feature_marker, trim_featured_after};
use super::fold::{clean_text, fold_text};
use super::text::Qualifier;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Segment<'a> {
    Text(&'a str),
    Bracket { content: &'a str, closed: bool },
}

#[derive(Clone, Debug)]
pub(crate) enum Meaning {
    Drop,
    Featured(String),
    Qualifiers(BTreeSet<Qualifier>),
    Version(String),
}

pub(crate) struct PlainAnalysis {
    pub(crate) text: String,
    pub(crate) qualifiers: BTreeSet<Qualifier>,
    pub(crate) featured: Vec<String>,
}

pub(crate) fn parse_segments(s: &str) -> Vec<Segment<'_>> {
    let mut segments = Vec::new();
    let mut text_start = 0;
    let mut pos = 0;
    while pos < s.len() {
        let Some(ch) = s[pos..].chars().next() else {
            break;
        };
        let ch_len = ch.len_utf8();
        let Some(expected_close) = closing_for(ch) else {
            pos += ch_len;
            continue;
        };
        let start = pos;
        let content_start = pos + ch_len;
        let mut stack = vec![expected_close];
        let mut cursor = content_start;
        let mut end = None;
        while cursor < s.len() {
            let Some(inner) = s[cursor..].chars().next() else {
                break;
            };
            let inner_len = inner.len_utf8();
            if let Some(close) = closing_for(inner) {
                stack.push(close);
            } else if let Some(depth) = stack.iter().rposition(|&close| close == inner) {
                stack.truncate(depth);
                if stack.is_empty() {
                    end = Some((cursor, inner_len));
                    break;
                }
            }
            cursor += inner_len;
        }
        if start > text_start {
            segments.push(Segment::Text(&s[text_start..start]));
        }
        match end {
            Some((close_at, close_len)) => {
                segments.push(Segment::Bracket {
                    content: &s[content_start..close_at],
                    closed: true,
                });
                pos = close_at + close_len;
                text_start = pos;
            }
            None => {
                segments.push(Segment::Bracket {
                    content: &s[content_start..],
                    closed: false,
                });
                pos = s.len();
                text_start = s.len();
            }
        }
    }
    if text_start < s.len() {
        segments.push(Segment::Text(&s[text_start..]));
    }
    segments
}

fn closing_for(open: char) -> Option<char> {
    Some(match open {
        '(' | '（' => ')',
        '[' | '［' => ']',
        '{' | '｛' => '}',
        '【' => '】',
        '「' => '」',
        '『' => '』',
        '《' => '》',
        '〈' => '〉',
        '〔' => '〕',
        _ => return None,
    })
}

fn is_dash(ch: char) -> bool {
    matches!(
        ch,
        '-' | '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2212}'
    )
}

fn split_last_dash(text: &str) -> Option<(&str, &str)> {
    let mut found = None;
    for (index, ch) in text.char_indices() {
        if !is_dash(ch) {
            continue;
        }
        let after = index + ch.len_utf8();
        let prev_space = text[..index].chars().next_back().is_some_and(char::is_whitespace);
        let next_space = text[after..].chars().next().is_some_and(char::is_whitespace);
        if prev_space && next_space {
            found = Some((index, after));
        }
    }
    let (start, after) = found?;
    let left = text[..start].trim_end();
    let right = text[after..].trim();
    if left.is_empty() || right.is_empty() {
        None
    } else {
        Some((left, right))
    }
}

pub(crate) fn parse_plain(plain: &str) -> PlainAnalysis {
    let mut text = plain.trim().to_owned();
    let mut qualifiers = BTreeSet::new();
    let mut featured = Vec::new();
    loop {
        let Some((left, suffix)) = split_last_dash(&text) else {
            break;
        };
        let meaning = classify(suffix);
        let left = left.to_owned();
        match meaning {
            Meaning::Qualifiers(found) => {
                qualifiers.extend(found);
                text = left;
            }
            Meaning::Drop => text = left,
            Meaning::Featured(name) => {
                featured.push(name);
                text = left;
            }
            Meaning::Version(_) => break,
        }
    }
    if let Some((start, end)) = find_feature_marker(&text, true) {
        let before = text[..start].trim_end().to_owned();
        let after = trim_featured_after(&text[end..]);
        if !before.is_empty() && !after.is_empty() {
            if let Some((names, title_tail)) = split_last_dash(&after) {
                let names = trim_featured_after(names);
                if !names.is_empty() {
                    featured.push(names);
                }
                text = format!("{before} - {title_tail}");
            } else {
                featured.push(after);
                text = before;
            }
        }
    }
    PlainAnalysis {
        text: text.trim().to_owned(),
        qualifiers,
        featured,
    }
}

pub(crate) fn classify(raw: &str) -> Meaning {
    let folded = fold_text(raw);
    let tokens = words(&folded);
    if tokens.is_empty() {
        let text = clean_text(&folded);
        return if text.is_empty() {
            Meaning::Drop
        } else {
            Meaning::Version(text)
        };
    }
    if is_feature_word(tokens[0]) {
        return match feature_tail_from(raw) {
            Some(name) => Meaning::Featured(name),
            None => Meaning::Drop,
        };
    }

    let mut qualifiers = BTreeSet::new();
    let mut remix = false;
    let mut has_remaster = false;
    let mut has_explicit = false;
    for &token in &tokens {
        match token {
            "live" | "unplugged" => {
                qualifiers.insert(Qualifier::Live);
            }
            "acoustic" => {
                qualifiers.insert(Qualifier::Acoustic);
            }
            "instrumental" | "instrumentals" => {
                qualifiers.insert(Qualifier::Instrumental);
            }
            "demo" | "demos" => {
                qualifiers.insert(Qualifier::Demo);
            }
            "edit" | "edited" | "edits" => {
                qualifiers.insert(Qualifier::Edit);
            }
            "cover" | "covers" => {
                qualifiers.insert(Qualifier::Cover);
            }
            "karaoke" => {
                qualifiers.insert(Qualifier::Karaoke);
            }
            "remix" | "remixes" | "remixed" | "rmx" => remix = true,
            "explicit" => has_explicit = true,
            _ if token.starts_with("remaster") => has_remaster = true,
            _ => {}
        }
    }

    if qualifiers.is_empty() && !remix {
        if has_remaster || has_explicit {
            let only_cosmetic = tokens
                .iter()
                .all(|token| is_cosmetic_word(token) || is_cosmetic_filler(token));
            if only_cosmetic {
                return Meaning::Drop;
            }
        }
        let text = clean_text(&folded);
        return if text.is_empty() {
            Meaning::Drop
        } else {
            Meaning::Version(text)
        };
    }

    if remix {
        let detail: Vec<&str> = tokens
            .iter()
            .copied()
            .filter(|token| {
                !is_qualifier_word(token)
                    && !is_cosmetic_word(token)
                    && !is_filler(token)
                    && !is_remix_connector(token)
                    && !(has_remaster && is_year_token(token))
            })
            .collect();
        qualifiers.insert(Qualifier::Remix(detail.join(" ")));
    } else {
        let mut extra: Vec<&str> = tokens
            .iter()
            .copied()
            .filter(|token| {
                !is_qualifier_word(token)
                    && !is_cosmetic_word(token)
                    && !is_filler(token)
                    && !(has_remaster && is_year_token(token))
            })
            .collect();
        if qualifiers.contains(&Qualifier::Edit) && qualifiers.len() == 1 {
            extra.retain(|token| !is_edit_modifier(token));
        }
        if !extra.is_empty() {
            qualifiers.insert(Qualifier::Version(extra.join(" ")));
        }
    }
    if qualifiers.is_empty() {
        Meaning::Drop
    } else {
        Meaning::Qualifiers(qualifiers)
    }
}

fn words(folded: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (index, ch) in folded.char_indices() {
        if ch.is_alphanumeric() {
            if start.is_none() {
                start = Some(index);
            }
        } else if let Some(from) = start.take() {
            tokens.push(&folded[from..index]);
        }
    }
    if let Some(from) = start {
        tokens.push(&folded[from..]);
    }
    tokens
}

fn is_feature_word(token: &str) -> bool {
    matches!(token, "feat" | "ft" | "featuring")
}

fn is_qualifier_word(token: &str) -> bool {
    matches!(
        token,
        "live"
            | "unplugged"
            | "acoustic"
            | "instrumental"
            | "instrumentals"
            | "demo"
            | "demos"
            | "edit"
            | "edited"
            | "edits"
            | "cover"
            | "covers"
            | "karaoke"
            | "remix"
            | "remixes"
            | "remixed"
            | "rmx"
    )
}

fn is_cosmetic_word(token: &str) -> bool {
    token == "explicit" || token.starts_with("remaster")
}

fn is_cosmetic_filler(token: &str) -> bool {
    matches!(
        token,
        "version"
            | "versions"
            | "edition"
            | "editions"
            | "digital"
            | "digitally"
            | "album"
            | "track"
            | "content"
            | "the"
            | "a"
            | "an"
    ) || token.chars().all(|ch| ch.is_ascii_digit())
}

fn is_filler(token: &str) -> bool {
    matches!(
        token,
        "version" | "versions" | "recording" | "recordings" | "session" | "sessions"
    )
}

fn is_remix_connector(token: &str) -> bool {
    matches!(token, "by" | "the" | "a" | "an" | "of" | "and" | "from" | "with")
}

fn is_edit_modifier(token: &str) -> bool {
    matches!(token, "radio" | "single" | "album" | "short" | "tv" | "clean")
}

fn is_year_token(token: &str) -> bool {
    token.len() == 4 && token.chars().all(|ch| ch.is_ascii_digit())
}

//! Reading what the user typed, escaping it for FTS5 and scoring it against names.

use nucleo_matcher::{Matcher, Utf32Str, Utf32String};

const MAX_TOKENS: usize = 16;
const MAX_TOKEN_CHARS: usize = 64;

const TIER_EXACT_WORD: u32 = 1000;
const TIER_PREFIX_WORD: u32 = 800;
const TIER_SUBSTRING: u32 = 600;
const TIER_TYPO_BASE: u32 = 450;
const TIER_FUZZY_BASE: u32 = 250;

const TITLE_EXACT: u32 = 5000;
const TITLE_PREFIX: u32 = 4000;
const TITLE_WORD: u32 = 2000;

#[derive(Clone)]
pub(super) struct Query {
    pub(super) tokens: Vec<QueryToken>,
    pub(super) phrase: String,
}

#[derive(Clone)]
pub(super) struct QueryToken {
    pub(super) text: String,
    pub(super) mask: u64,
    pub(super) ascii: bool,
    pub(super) char_len: usize,
    needle: Utf32String,
}

impl Query {
    /// Splits the text into folded words. Signs and spaces produce nothing.
    pub(super) fn parse(text: &str) -> Self {
        let mut tokens: Vec<QueryToken> = Vec::new();
        let mut current = String::new();
        let mut mask = 0u64;
        let mut ascii = true;
        let mut chars = 0usize;

        for c in text.chars() {
            if c.is_alphanumeric() {
                if tokens.len() >= MAX_TOKENS {
                    break;
                }
                if chars < MAX_TOKEN_CHARS {
                    let folded = fold_char(c);
                    current.push(folded);
                    chars += 1;
                    if folded.is_ascii_lowercase() {
                        mask |= 1 << ((folded as u8) - b'a');
                    } else if folded.is_ascii_digit() {
                        mask |= 1 << (26 + ((folded as u8) - b'0'));
                    } else if !folded.is_ascii() {
                        ascii = false;
                    }
                }
            } else if !current.is_empty() {
                push_token(&mut tokens, &mut current, mask, ascii, chars);
                mask = 0;
                ascii = true;
                chars = 0;
            }
        }
        if !current.is_empty() && tokens.len() < MAX_TOKENS {
            push_token(&mut tokens, &mut current, mask, ascii, chars);
        }
        let phrase = tokens
            .iter()
            .map(|token| token.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        Self { tokens, phrase }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    /// Every word is a quoted FTS5 string used as a prefix. The text cannot reach FTS5 syntax.
    pub(super) fn fts_expression(&self) -> String {
        self.tokens
            .iter()
            .map(|token| format!("\"{}\"*", token.text.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" AND ")
    }
}

fn push_token(tokens: &mut Vec<QueryToken>, current: &mut String, mask: u64, ascii: bool, char_len: usize) {
    if tokens.iter().any(|token| token.text == current.as_str()) {
        current.clear();
        return;
    }
    let text = std::mem::take(current);
    let needle = Utf32String::from(text.as_str());
    tokens.push(QueryToken {
        text,
        mask,
        ascii,
        char_len,
        needle,
    });
}

/// Folds case and Latin accents so that `Jóga` and `joga` are the same word.
fn fold_char(c: char) -> char {
    let normalized = nucleo_matcher::chars::normalize(c);
    normalized.to_lowercase().next().unwrap_or(normalized)
}

pub(super) fn normalize_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    append_normalized(&mut out, raw);
    out
}

/// Appends the folded alphanumeric words of `raw`, separated by single spaces.
pub(super) fn append_normalized(out: &mut String, raw: &str) {
    let mut pending_space = !out.is_empty();
    for c in raw.chars() {
        if c.is_alphanumeric() {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            out.push(fold_char(c));
        } else {
            pending_space = true;
        }
    }
}

pub(super) fn mask_of(text: &str) -> u64 {
    let mut mask = 0u64;
    for &byte in text.as_bytes() {
        if byte.is_ascii_lowercase() {
            mask |= 1 << (byte - b'a');
        } else if byte.is_ascii_digit() {
            mask |= 1 << (26 + (byte - b'0'));
        }
    }
    mask
}

/// Scores a track entry or another already-normalized name. All query words must match.
pub(super) fn score_haystack(
    query: &Query,
    title: &str,
    haystack: &str,
    mask: u64,
    matcher: &mut Matcher,
) -> Option<u32> {
    if query.tokens.is_empty() {
        return None;
    }
    // All words are required. Reject an impossible later word before doing
    // substring, edit-distance or fuzzy matching on the earlier ones.
    for token in &query.tokens {
        if token.ascii {
            let missing = token.mask & !mask;
            if missing != 0 && (token.char_len < 4 || !missing.is_power_of_two()) {
                return None;
            }
        }
    }
    let mut total = 0u32;
    for token in &query.tokens {
        total = total.saturating_add(token_score(token, haystack, mask, matcher)?);
    }
    Some(total.saturating_add(title_bonus(&query.phrase, title)))
}

/// Scores a raw name, with `extra` searched beside it (an album's artist, for example).
pub(super) fn score_text(query: &Query, title: &str, extra: &str, matcher: &mut Matcher) -> Option<u32> {
    if query.tokens.is_empty() {
        return None;
    }
    let title = normalize_text(title);
    let mut haystack = String::with_capacity(title.len() + extra.len() + 1);
    haystack.push_str(&title);
    if !extra.is_empty() {
        append_normalized(&mut haystack, extra);
    }
    let mask = mask_of(&haystack);
    score_haystack(query, &title, &haystack, mask, matcher)
}

fn token_score(token: &QueryToken, haystack: &str, mask: u64, matcher: &mut Matcher) -> Option<u32> {
    if token.ascii {
        let missing = token.mask & !mask;
        if missing == 0
            && let Some(quality) = substring_quality(haystack, &token.text)
        {
            return Some(quality);
        }
        if token.char_len >= 4 && edit_word_match(haystack, token) {
            return Some(typo_quality(token.char_len));
        }
        if missing == 0
            && token.char_len >= 2
            && let Some(score) = fuzzy_word_match(haystack, token, matcher)
        {
            return Some(fuzzy_quality(score));
        }
        None
    } else {
        if let Some(quality) = substring_quality(haystack, &token.text) {
            return Some(quality);
        }
        // A non-Latin needle cannot match a purely ASCII haystack by edit or subsequence.
        if haystack.is_ascii() {
            return None;
        }
        if token.char_len >= 4 && edit_word_match(haystack, token) {
            return Some(typo_quality(token.char_len));
        }
        if token.char_len >= 2
            && let Some(score) = fuzzy_word_match(haystack, token, matcher)
        {
            return Some(fuzzy_quality(score));
        }
        None
    }
}

fn substring_quality(haystack: &str, needle: &str) -> Option<u32> {
    if needle.is_empty() {
        return None;
    }
    let mut found = false;
    let mut prefix = false;
    for (index, _) in haystack.match_indices(needle) {
        found = true;
        let before = haystack[..index].chars().next_back();
        let after_index = index + needle.len();
        let after = haystack[after_index..].chars().next();
        let before_boundary = before.is_none_or(|c| c == ' ');
        let after_boundary = after.is_none_or(|c| c == ' ');
        if before_boundary && after_boundary {
            return Some(TIER_EXACT_WORD);
        }
        if before_boundary {
            prefix = true;
        }
    }
    if !found {
        None
    } else if prefix {
        Some(TIER_PREFIX_WORD)
    } else {
        Some(TIER_SUBSTRING)
    }
}

fn edit_word_match(haystack: &str, token: &QueryToken) -> bool {
    if token.ascii {
        let needle = token.text.as_bytes();
        for word in haystack.split(' ') {
            let candidate = word.as_bytes();
            if candidate.len().abs_diff(needle.len()) > 1 || !candidate.is_ascii() {
                continue;
            }
            if within_one_edit(needle, candidate) {
                return true;
            }
        }
        false
    } else {
        let needle: Vec<char> = token.text.chars().collect();
        for word in haystack.split(' ') {
            if word.is_empty() || word.is_ascii() {
                continue;
            }
            let candidate: Vec<char> = word.chars().collect();
            if candidate.len().abs_diff(needle.len()) > 1 {
                continue;
            }
            if within_one_edit(&needle, &candidate) {
                return true;
            }
        }
        false
    }
}

/// True for a swap of two neighbours, a missing letter, a doubled letter or one wrong letter.
fn within_one_edit<T: PartialEq + Copy>(a: &[T], b: &[T]) -> bool {
    let len_a = a.len();
    let len_b = b.len();
    if len_a == len_b {
        let mut first: Option<usize> = None;
        for (index, (left, right)) in a.iter().zip(b).enumerate() {
            if left != right {
                match first {
                    None => first = Some(index),
                    Some(previous) => {
                        if index != previous + 1
                            || a[previous] != b[index]
                            || a[index] != b[previous]
                            || a[index + 1..] != b[index + 1..]
                        {
                            return false;
                        }
                        return true;
                    }
                }
            }
        }
        true
    } else if len_a.abs_diff(len_b) == 1 {
        let (short, long) = if len_a < len_b { (a, b) } else { (b, a) };
        let mut index = 0;
        while index < short.len() && short[index] == long[index] {
            index += 1;
        }
        short[index..] == long[index + 1..]
    } else {
        false
    }
}

fn fuzzy_word_match(haystack: &str, token: &QueryToken, matcher: &mut Matcher) -> Option<u16> {
    let needle = token.needle.slice(..);
    let mut best: Option<u16> = None;
    let mut buffer = Vec::new();
    for word in haystack.split(' ') {
        if word.is_empty() {
            continue;
        }
        if !token.ascii && word.is_ascii() {
            continue;
        }
        let hay = if word.is_ascii() {
            Utf32Str::Ascii(word.as_bytes())
        } else {
            Utf32Str::new(word, &mut buffer)
        };
        if hay.len() < needle.len() {
            continue;
        }
        if let Some(score) = matcher.fuzzy_match(hay, needle)
            && best.is_none_or(|current| score > current)
        {
            best = Some(score);
        }
    }
    best
}

fn typo_quality(char_len: usize) -> u32 {
    TIER_TYPO_BASE + (char_len.min(12) as u32) * 5
}

fn fuzzy_quality(score: u16) -> u32 {
    TIER_FUZZY_BASE + u32::from(score).min(600) / 4
}

fn title_bonus(phrase: &str, title: &str) -> u32 {
    if phrase.is_empty() || title.is_empty() {
        return 0;
    }
    if title == phrase {
        return TITLE_EXACT;
    }
    if let Some(rest) = title.strip_prefix(phrase)
        && rest.starts_with(' ')
    {
        return TITLE_PREFIX;
    }
    for (index, _) in title.match_indices(phrase) {
        let before = title[..index].chars().next_back();
        let after_index = index + phrase.len();
        let after = title[after_index..].chars().next();
        let before_boundary = before.is_none_or(|c| c == ' ');
        let after_boundary = after.is_none_or(|c| c == ' ');
        if before_boundary && after_boundary {
            return TITLE_WORD;
        }
    }
    0
}

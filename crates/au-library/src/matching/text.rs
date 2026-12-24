//! Titles split into a base and qualifiers.

use std::collections::BTreeSet;

use super::fold::{clean_text, encode_fallback, fold_text, nfkc};
use super::parse::{classify, parse_plain, parse_segments, Meaning, Segment};

/// A title split into its base and the qualifiers that keep versions apart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NormalTitle {
    pub base: String,
    pub qualifiers: BTreeSet<Qualifier>,
}

/// What makes one recording different from another with the same base title.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Qualifier {
    Live,
    Remix(String),
    Acoustic,
    Instrumental,
    Demo,
    Edit,
    Cover,
    Karaoke,
    Version(String),
}

/// Returns the normalised base title and the version qualifiers of `s`.
pub fn normalize_title(s: &str) -> NormalTitle {
    analyze_title(s).0
}

/// Returns the normalised title and any featured artists moved out of it.
pub(crate) fn analyze_title(s: &str) -> (NormalTitle, Vec<String>) {
    if let Some(title) = decode_key_title(s) {
        return (title, Vec::new());
    }
    let wide = nfkc(s);
    let segments = parse_segments(&wide);
    let mut qualifiers = BTreeSet::new();
    let mut featured = Vec::new();
    let mut text_parts = Vec::new();
    for segment in segments {
        match segment {
            Segment::Text(text) => {
                if !text.trim().is_empty() {
                    text_parts.push(text);
                }
            }
            Segment::Bracket { content, closed } => {
                if closed {
                    match classify(content) {
                        Meaning::Drop => {}
                        Meaning::Featured(name) => featured.push(name),
                        Meaning::Qualifiers(found) => qualifiers.extend(found),
                        Meaning::Version(text) => {
                            if !text.is_empty() {
                                qualifiers.insert(Qualifier::Version(text));
                            }
                        }
                    }
                } else {
                    // An unclosed bracket might not even be a bracket. Keep its text as a version.
                    let text = clean_text(&fold_text(content));
                    if !text.is_empty() {
                        qualifiers.insert(Qualifier::Version(text));
                    }
                }
            }
        }
    }
    let plain = text_parts.join(" ");
    let parsed = parse_plain(&plain);
    qualifiers.extend(parsed.qualifiers);
    featured.extend(parsed.featured);

    let mut base = clean_text(&fold_text(&parsed.text));
    if base.is_empty() {
        // A title made only of a qualifier (or brackets) keeps its whole text as the title.
        let raw = clean_text(&fold_text(&wide));
        let mut candidate = if raw.is_empty() { encode_fallback(s) } else { raw };
        for _ in 0..4 {
            let next = clean_text(&fold_text(&parse_plain(&candidate).text));
            if next.is_empty() || next == candidate {
                break;
            }
            candidate = next;
        }
        base = candidate;
        qualifiers.clear();
        featured.clear();
    }
    (NormalTitle { base, qualifiers }, featured)
}

/// Reads the title part of a stored match key (`base|qualifier...`) back as a title, so keying a
/// key's own title changes nothing.
fn decode_key_title(s: &str) -> Option<NormalTitle> {
    if !s.contains('|') || s.contains(" |") || s.contains("| ") {
        return None;
    }
    let mut parts = s.split('|');
    let base = clean_text(&fold_text(parts.next()?));
    if base.is_empty() {
        return None;
    }
    let mut qualifiers = BTreeSet::new();
    for part in parts {
        qualifiers.insert(decode_qualifier(part.trim())?);
    }
    Some(NormalTitle { base, qualifiers })
}

fn decode_qualifier(token: &str) -> Option<Qualifier> {
    match token {
        "live" => Some(Qualifier::Live),
        "acoustic" => Some(Qualifier::Acoustic),
        "instrumental" => Some(Qualifier::Instrumental),
        "demo" => Some(Qualifier::Demo),
        "edit" => Some(Qualifier::Edit),
        "cover" => Some(Qualifier::Cover),
        "karaoke" => Some(Qualifier::Karaoke),
        "remix" => Some(Qualifier::Remix(String::new())),
        _ => token
            .strip_prefix("remix:")
            .map(|rest| Qualifier::Remix(clean_text(&fold_text(rest))))
            .or_else(|| {
                token
                    .strip_prefix("version:")
                    .map(|rest| Qualifier::Version(clean_text(&fold_text(rest))))
            }),
    }
}

//! Featured-artist markers (`feat.`, `ft.`, `featuring`).

/// Finds the first feature marker, returning the byte span of its word.
pub(crate) fn find_feature_marker(text: &str, require_dot: bool) -> Option<(usize, usize)> {
    let mut token_start = None;
    for (index, ch) in text.char_indices() {
        if ch.is_alphanumeric() {
            if token_start.is_none() {
                token_start = Some(index);
            }
            continue;
        }
        if let Some(start) = token_start.take()
            && let Some(found) = feature_marker_at(text, start, index, require_dot)
        {
            return Some(found);
        }
    }
    if let Some(start) = token_start
        && let Some(found) = feature_marker_at(text, start, text.len(), require_dot)
    {
        return Some(found);
    }
    None
}

fn feature_marker_at(text: &str, start: usize, end: usize, require_dot: bool) -> Option<(usize, usize)> {
    let token = &text[start..end];
    if token.eq_ignore_ascii_case("featuring") {
        return Some((start, end));
    }
    if token.eq_ignore_ascii_case("feat") || token.eq_ignore_ascii_case("ft") {
        if require_dot && !text[end..].starts_with('.') {
            return None;
        }
        return Some((start, end));
    }
    None
}

/// Trims separators around the names after a feature marker.
pub(crate) fn trim_featured_after(raw: &str) -> String {
    let start = raw.trim_start_matches(|ch: char| {
        ch.is_whitespace() || matches!(ch, '.' | ':' | '：' | ';' | ',' | '-' | '–' | '—')
    });
    start
        .trim_end_matches(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ';' | ':' | '：'))
        .to_owned()
}

/// The names after a leading feature marker in a bracket.
pub(crate) fn feature_tail_from(raw: &str) -> Option<String> {
    let (_, end) = find_feature_marker(raw, false)?;
    let tail = trim_featured_after(&raw[end..]);
    if tail.is_empty() {
        None
    } else {
        Some(tail)
    }
}

/// Splits an artist string into its primary and featured artists.
pub(crate) fn split_feature_artists(raw: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = raw.trim().to_owned();
    loop {
        let Some((start, end)) = find_feature_marker(&rest, false) else {
            break;
        };
        let before = rest[..start].trim().to_owned();
        let after = trim_featured_after(&rest[end..]);
        if before.is_empty() || after.is_empty() {
            break;
        }
        names.push(before);
        rest = after;
    }
    if !rest.is_empty() {
        names.push(rest.trim().to_owned());
    }
    names.into_iter().filter(|name| !name.is_empty()).collect()
}

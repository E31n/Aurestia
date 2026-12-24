//! Names of untagged files: `03 - Artist - Title.mp3` and `noise.mp3`.

pub(crate) struct FileNameInfo {
    pub title: String,
    pub artist: Option<String>,
    pub track_no: Option<u16>,
}

pub(crate) fn parse_file_name(name: &str) -> FileNameInfo {
    let base = name.rsplit(|c: char| c == '/' || c == '\\').next().unwrap_or(name);
    let stem = match base.rfind('.') {
        Some(dot) if dot > 0 => &base[..dot],
        _ => base,
    };
    let stem = stem.trim();
    if stem.is_empty() {
        return FileNameInfo {
            title: "Unknown".to_string(),
            artist: None,
            track_no: None,
        };
    }
    let (track_no, rest) = strip_track_prefix(stem);
    let parts: Vec<&str> = rest
        .split(" - ")
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let (artist, title) = match parts.as_slice() {
        [] => (None, stem.to_string()),
        [only] => (None, (*only).to_string()),
        [first, tail @ ..] => (Some((*first).to_string()), tail.join(" - ")),
    };
    let title = if title.is_empty() { stem.to_string() } else { title };
    FileNameInfo {
        title,
        artist,
        track_no,
    }
}

fn strip_track_prefix(stem: &str) -> (Option<u16>, &str) {
    let bytes = stem.as_bytes();
    let mut end = 0;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end == 0 || end > 4 {
        return (None, stem);
    }
    let Ok(number) = stem[..end].parse::<u32>() else {
        return (None, stem);
    };
    if number == 0 || number > 999 {
        return (None, stem);
    }
    let rest_raw = &stem[end..];
    let starts_with_space = rest_raw.chars().next().is_some_and(|c| c.is_whitespace());
    let has_separator = starts_with_space
        || rest_raw.starts_with('.')
        || rest_raw.starts_with('-')
        || rest_raw.starts_with('_')
        || rest_raw.starts_with(')');
    if !has_separator {
        return (None, stem);
    }
    let rest = rest_raw
        .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '.' | '_' | ')'))
        .trim();
    if rest.is_empty() {
        return (None, stem);
    }
    match u16::try_from(number) {
        Ok(track_no) => (Some(track_no), rest),
        Err(_) => (None, stem),
    }
}

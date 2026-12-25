//! Names of untagged files: `03 - Artist - Title.mp3`, `noise.mp3`, and what downloaders for video sites write,
//! `Title - Channel - Topic.m4a` and `Artist - Title [Official Video] - Artist.m4a`.

pub(crate) struct FileNameInfo {
    pub title: String,
    pub artist: Option<String>,
    pub track_no: Option<u16>,
}

pub(crate) fn parse_file_name(name: &str) -> FileNameInfo {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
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
    let rest = without_noise(&plain_signs(rest));
    let parts: Vec<&str> = rest
        .split(" - ")
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let (artist, title) = match parts.as_slice() {
        [] => (None, stem.to_string()),
        [only] => (None, (*only).to_string()),
        // A channel that a video site made for an artist.
        [title @ .., artist, "Topic"] if !title.is_empty() => (Some((*artist).to_string()), title.join(" - ")),
        [first, title @ .., last] if !title.is_empty() && first.to_lowercase() == last.to_lowercase() => {
            (Some((*first).to_string()), title.join(" - "))
        }
        // Names in two scripts are names of artists: the video's title came first.
        [title, artist] if artist.contains(" / ") && !title.contains(" / ") => {
            (Some((*artist).to_string()), (*title).to_string())
        }
        [first, tail @ ..] => (Some((*first).to_string()), tail.join(" - ")),
    };
    let title = if title.is_empty() { stem.to_string() } else { title };
    FileNameInfo {
        title,
        artist,
        track_no,
    }
}

/// Downloaders write look-alikes for the signs that a file name cannot hold.
fn plain_signs(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '\u{29F8}' => '/',
            '\u{29F9}' => '\\',
            '\u{FF5C}' => '|',
            '\u{FF0A}' => '*',
            '\u{FF02}' => '"',
            other => other,
        })
        .collect()
}

/// Drops brackets that only speak of the video, such as `[Official Music Video]`. All others belong to the name.
fn without_noise(name: &str) -> String {
    let mut kept = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(open) = rest.find(['(', '[']) {
        let close = if rest[open..].starts_with('(') { ')' } else { ']' };
        let Some(end) = rest[open..].find(close).map(|at| open + at) else {
            break;
        };
        if is_noise(&rest[open + 1..end]) {
            kept.push_str(rest[..open].trim_end());
        } else {
            kept.push_str(&rest[..=end]);
        }
        rest = &rest[end + 1..];
    }
    kept.push_str(rest);
    let kept = kept.trim();
    if kept.is_empty() {
        name.to_string()
    } else {
        kept.to_string()
    }
}

fn is_noise(text: &str) -> bool {
    const ALONE: [&str; 9] = [
        "mv",
        "m/v",
        "pv",
        "hd",
        "hq",
        "4k",
        "lyrics",
        "visualizer",
        "visualiser",
    ];
    const WORDS: [&str; 13] = [
        "official",
        "music",
        "video",
        "audio",
        "lyric",
        "lyrics",
        "mv",
        "m/v",
        "hd",
        "4k",
        "visualizer",
        "visualiser",
        "clip",
    ];
    let text = text.trim().to_lowercase();
    ALONE.contains(&text.as_str())
        || (text.split_whitespace().count() > 1 && text.split_whitespace().all(|word| WORDS.contains(&word)))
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

#[cfg(test)]
mod tests {
    use super::parse_file_name;

    #[test]
    fn names_from_video_sites() {
        let cases = [
            ("03 - Harbor Trio - Paper Boats.mp3", Some("Harbor Trio"), "Paper Boats"),
            (
                "Paper Boats - Harbor Trio - Topic.m4a",
                Some("Harbor Trio"),
                "Paper Boats",
            ),
            (
                "Paper - Boats - Harbor Trio - Topic.m4a",
                Some("Harbor Trio"),
                "Paper - Boats",
            ),
            (
                "Harbor Trio - Paper Boats [Official Video] - harbor trio.m4a",
                Some("Harbor Trio"),
                "Paper Boats",
            ),
            (
                "Harbor Trio - Paper Boats (for Some Game) [Official Music Video] - Harbor Trio.m4a",
                Some("Harbor Trio"),
                "Paper Boats (for Some Game)",
            ),
            (
                "BOATS - 港三重奏 \u{29F8} HarborTrio[x].m4a",
                Some("港三重奏 / HarborTrio[x]"),
                "BOATS",
            ),
            (
                "Harbor Trio - Paper Boats (Live).flac",
                Some("Harbor Trio"),
                "Paper Boats (Live)",
            ),
            ("Harbor Trio - Video.flac", Some("Harbor Trio"), "Video"),
            ("[Official Video].mp4", None, "[Official Video]"),
        ];
        for (name, artist, title) in cases {
            let found = parse_file_name(name);
            assert_eq!(
                (found.artist.as_deref(), found.title.as_str()),
                (artist, title),
                "{name}"
            );
        }
    }
}

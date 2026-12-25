//! Safe file names: `Artist/Album/01 Title.ext`, usable on Windows too, at most 180 bytes in all.

use au_contracts::model::Codec;

use super::downloads_root_for;
use super::version::VersionInfo;

/// The extension a finished download gets for its actual codec.
pub(crate) fn extension(codec: Codec) -> &'static str {
    match codec {
        Codec::Flac => "flac",
        Codec::Alac | Codec::Aac | Codec::HeAac => "m4a",
        Codec::Wav => "wav",
        Codec::Aiff => "aiff",
        Codec::Mp3 => "mp3",
        Codec::Opus => "opus",
        Codec::Vorbis => "ogg",
        _ => "bin",
    }
}

/// The full path inside the app's files. `collide` above 1 adds ` (2)`, ` (3)` and so on before the extension.
pub(crate) fn build_path(data_dir: &str, info: &VersionInfo, codec: Codec, collide: u32) -> String {
    let root = downloads_root_for(data_dir);
    let ext = extension(codec);
    let mut artist = sanitize(&info.artist, "Unknown Artist");
    let mut album = sanitize(&info.album, "Unknown Album");
    let mut title = sanitize(&info.title, "Unknown Title");
    let suffix = if collide > 1 {
        format!(" ({collide})")
    } else {
        String::new()
    };
    let prefix = prefix(info);
    let make =
        |artist: &str, album: &str, title: &str| format!("{root}/{artist}/{album}/{prefix}{title}{suffix}.{ext}");
    let mut path = make(&artist, &album, &title);
    while path.len() > 180 {
        let choices = [
            (!title.is_empty(), title.len(), 2usize),
            (artist.chars().count() > 1, artist.len(), 0usize),
            (album.chars().count() > 1, album.len(), 1usize),
        ];
        let Some((_, _, which)) = choices
            .iter()
            .filter(|(can, _, _)| *can)
            .max_by_key(|(_, len, _)| *len)
            .copied()
        else {
            break;
        };
        shorten(match which {
            0 => &mut artist,
            1 => &mut album,
            _ => &mut title,
        });
        path = make(&artist, &album, &title);
    }
    path
}

/// Windows drops a space or a dot at the end of a name, and then the file is somewhere else than we say.
fn shorten(name: &mut String) {
    name.pop();
    while name.len() > 1 && name.ends_with([' ', '.']) {
        name.pop();
    }
}

fn prefix(info: &VersionInfo) -> String {
    match (info.disc_no.filter(|disc| *disc > 1), info.track_no) {
        (Some(disc), Some(track)) => format!("{disc}-{track:02} "),
        (Some(disc), None) => format!("{disc}-"),
        (None, Some(track)) => format!("{track:02} "),
        (None, None) => String::new(),
    }
}

fn sanitize(text: &str, fallback: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim_matches(' ').trim_end_matches([' ', '.']);
    let mut cleaned = trimmed.to_owned();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        cleaned = fallback.to_owned();
    }
    if reserved(&cleaned) {
        cleaned.insert(0, '_');
    }
    cleaned
}

fn reserved(name: &str) -> bool {
    let trimmed = name.trim_end_matches([' ', '.']);
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    let stem = stem.trim_end_matches(' ').to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

#[cfg(test)]
mod tests {
    use super::shorten;

    #[test]
    fn a_shortened_name_ends_with_a_letter() {
        let mut name = "Live at Budokan ... X".to_owned();
        shorten(&mut name);
        assert_eq!(name, "Live at Budokan");
        let mut short = "A B".to_owned();
        shorten(&mut short);
        assert_eq!(short, "A");
    }
}

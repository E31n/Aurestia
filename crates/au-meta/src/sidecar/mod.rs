//! Lyrics files next to a song.

#[cfg(not(target_family = "wasm"))]
use std::fs::File;
#[cfg(not(target_family = "wasm"))]
use std::io::Read;
#[cfg(not(target_family = "wasm"))]
use std::path::{Path, PathBuf};

#[cfg(not(target_family = "wasm"))]
use au_contracts::lyrics::{LyricsFormat, LyricsLayer, RawLyrics};
#[cfg(not(target_family = "wasm"))]
use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};

#[cfg(not(target_family = "wasm"))]
use crate::read::{detect_lyrics_format, lrc_language};

#[cfg(not(target_family = "wasm"))]
const MAX_SIDECAR_BYTES: u64 = 8 * 1024 * 1024;

/// Reads `.ttml`, `.lrc` and `.txt` files with the song's name in its folder.
#[cfg(not(target_family = "wasm"))]
pub fn find_sidecars(path: &Path) -> Vec<RawLyrics> {
    let Some(folder) = path.parent() else {
        return Vec::new();
    };
    let folder = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let stem_lower = stem.to_lowercase();
    let mut found: Vec<(u8, String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some((file_stem, extension)) = split_name(name) else {
            continue;
        };
        if file_stem.to_lowercase() != stem_lower {
            continue;
        }
        let rank = match extension.to_ascii_lowercase().as_str() {
            "ttml" => 0u8,
            "lrc" => 1u8,
            "txt" => 2u8,
            _ => continue,
        };
        found.push((rank, name.to_string(), entry.path()));
    }
    found.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.to_lowercase().cmp(&right.1.to_lowercase()))
    });

    let mut lyrics = Vec::new();
    for (rank, _, sidecar_path) in found {
        let Ok(file) = File::open(&sidecar_path) else {
            continue;
        };
        let Ok(metadata) = file.metadata() else {
            continue;
        };
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_SIDECAR_BYTES {
            continue;
        }
        let mut bytes = Vec::new();
        let mut limited = file.take(MAX_SIDECAR_BYTES + 1);
        if limited.read_to_end(&mut bytes).is_err() {
            continue;
        }
        let Ok(length) = u64::try_from(bytes.len()) else {
            continue;
        };
        if length == 0 || length > MAX_SIDECAR_BYTES {
            continue;
        }
        let Some(decoded) = decode_sidecar(&bytes) else {
            continue;
        };
        let body = decoded.trim_start_matches('\u{feff}').to_string();
        if body.trim().is_empty() {
            continue;
        }
        let format = match rank {
            0 => LyricsFormat::Ttml,
            1 => match detect_lyrics_format(&body) {
                LyricsFormat::EnhancedLrc => LyricsFormat::EnhancedLrc,
                _ => LyricsFormat::Lrc,
            },
            _ => LyricsFormat::Plain,
        };
        let lang = if rank == 1 { lrc_language(&body) } else { None };
        lyrics.push(RawLyrics {
            format,
            lang,
            body,
            layer: LyricsLayer::Main,
        });
    }
    lyrics
}

#[cfg(not(target_family = "wasm"))]
fn split_name(name: &str) -> Option<(&str, &str)> {
    let (stem, extension) = name.rsplit_once('.')?;
    if stem.is_empty() || extension.is_empty() {
        return None;
    }
    Some((stem, extension))
}

#[cfg(not(target_family = "wasm"))]
fn decode_sidecar(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    if let Some((encoding, bom_len)) = encoding_rs::Encoding::for_bom(bytes) {
        let rest = bytes.get(bom_len..)?;
        let (text, _, _) = encoding.decode(rest);
        return Some(text.into_owned());
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Some(text.to_string());
    }
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(bytes, true);
    let encoding = detector.guess(None, Utf8Detection::Deny);
    let (text, _, _) = encoding.decode(bytes);
    Some(text.into_owned())
}

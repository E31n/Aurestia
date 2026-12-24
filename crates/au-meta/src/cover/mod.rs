//! Covers in songs and folders.

mod scan;

#[cfg(not(target_family = "wasm"))]
use std::fs::{self, File};
#[cfg(not(target_family = "wasm"))]
use std::io::{BufReader, Read};
#[cfg(not(target_family = "wasm"))]
use std::path::{Path, PathBuf};

#[cfg(not(target_family = "wasm"))]
use au_contracts::error::CoreError;
#[cfg(not(target_family = "wasm"))]
use lofty::config::ParseOptions;
#[cfg(not(target_family = "wasm"))]
use lofty::file::{TaggedFile, TaggedFileExt};
#[cfg(not(target_family = "wasm"))]
use lofty::picture::{Picture, PictureType};
#[cfg(not(target_family = "wasm"))]
use lofty::probe::Probe;

#[cfg(not(target_family = "wasm"))]
use crate::read::{map_io_error, map_lofty_error};

pub(crate) use scan::has_embedded_cover;

/// An embedded cover or one of the images next to a song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverImage {
    pub data: Vec<u8>,
    pub mime: String,
}

#[cfg(not(target_family = "wasm"))]
const MAX_COVER_BYTES: u64 = 32 * 1024 * 1024;

/// Reads the front cover embedded in a file, else `cover.*`, `folder.*` or `front.*` next to it.
#[cfg(not(target_family = "wasm"))]
pub fn read_cover(path: &Path) -> Result<Option<CoverImage>, CoreError> {
    let file = File::open(path).map_err(|error| map_io_error(&error))?;
    let options = ParseOptions::new()
        .read_properties(false)
        .read_tags(true)
        .read_cover_art(true);
    let mut reader = BufReader::with_capacity(16 * 1024, file);
    let parsed = Probe::new(&mut reader)
        .options(options)
        .guess_file_type()
        .map_err(|error| map_io_error(&error))
        .and_then(|probe| probe.read().map_err(map_lofty_error));
    match parsed {
        Ok(tagged) => match best_embedded_cover(&tagged) {
            Some(cover) => Ok(Some(cover)),
            None => Ok(folder_cover(path)),
        },
        Err(error) => match folder_cover(path) {
            Some(cover) => Ok(Some(cover)),
            None => Err(error),
        },
    }
}

#[cfg(not(target_family = "wasm"))]
fn best_embedded_cover(tagged: &TaggedFile) -> Option<CoverImage> {
    let mut fallback: Option<&Picture> = None;
    for tag in tagged.tags() {
        for picture in tag.pictures() {
            if picture.data().is_empty() {
                continue;
            }
            if picture.pic_type() == PictureType::CoverFront {
                return Some(cover_from_picture(picture));
            }
            if fallback.is_none() {
                fallback = Some(picture);
            }
        }
    }
    fallback.map(cover_from_picture)
}

#[cfg(not(target_family = "wasm"))]
fn cover_from_picture(picture: &Picture) -> CoverImage {
    let data = picture.data().to_vec();
    let tagged_mime = picture
        .mime_type()
        .map(|mime| mime.as_str())
        .filter(|mime| mime.starts_with("image/") && mime.len() > "image/".len())
        .map(str::to_owned);
    let mime = sniff_mime(&data)
        .map(str::to_owned)
        .or(tagged_mime)
        .unwrap_or_else(|| "application/octet-stream".to_string());
    CoverImage { data, mime }
}

#[cfg(not(target_family = "wasm"))]
fn sniff_mime(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.starts_with(b"RIFF")
        && data
            .get(8..12)
            .is_some_and(|chunk| chunk == b"WEBP".as_slice())
    {
        Some("image/webp")
    } else if data.starts_with(b"BM") {
        Some("image/bmp")
    } else if data.starts_with(b"II*\0") || data.starts_with(b"MM\0*") {
        Some("image/tiff")
    } else {
        None
    }
}

#[cfg(not(target_family = "wasm"))]
fn mime_from_extension(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let mime = match extension.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "avif" => "image/avif",
        _ => return None,
    };
    Some(mime.to_string())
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
fn folder_cover(path: &Path) -> Option<CoverImage> {
    let folder = path.parent()?;
    let folder = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    let entries = fs::read_dir(folder).ok()?;
    let mut candidates: Vec<(u8, u8, String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        let Some((stem, extension)) = split_name(&name) else {
            continue;
        };
        let stem_rank = match stem.to_ascii_lowercase().as_str() {
            "cover" => 0u8,
            "folder" => 1u8,
            "front" => 2u8,
            _ => continue,
        };
        let extension_rank = match extension.to_ascii_lowercase().as_str() {
            "jpg" => 0u8,
            "jpeg" => 1u8,
            "png" => 2u8,
            "webp" => 3u8,
            "gif" => 4u8,
            "bmp" => 5u8,
            "tif" => 6u8,
            "tiff" => 7u8,
            "avif" => 8u8,
            _ => continue,
        };
        candidates.push((stem_rank, extension_rank, name.to_lowercase(), entry.path()));
    }
    candidates.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.cmp(&right.1))
            .then_with(|| left.2.cmp(&right.2))
    });
    for (_, _, _, candidate) in candidates {
        if let Some(cover) = read_cover_file(&candidate) {
            return Some(cover);
        }
    }
    None
}

#[cfg(not(target_family = "wasm"))]
fn read_cover_file(path: &Path) -> Option<CoverImage> {
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_COVER_BYTES {
        return None;
    }
    let mut data = Vec::new();
    let mut limited = file.take(MAX_COVER_BYTES + 1);
    limited.read_to_end(&mut data).ok()?;
    let length = u64::try_from(data.len()).ok()?;
    if length == 0 || length > MAX_COVER_BYTES {
        return None;
    }
    let mime = sniff_mime(&data)
        .map(str::to_owned)
        .or_else(|| mime_from_extension(path))
        .unwrap_or_else(|| "application/octet-stream".to_string());
    Some(CoverImage { data, mime })
}

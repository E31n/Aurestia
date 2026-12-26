//! Reading tags and properties out of a music file.

mod filename;
mod parse;
mod text;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufReader, Read, Seek, SeekFrom};
#[cfg(not(target_family = "wasm"))]
use std::path::Path;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::lyrics::RawLyrics;
use au_contracts::provider::RemoteTrack;
use lofty::config::ParseOptions;
use lofty::error::FileParseError;
use lofty::file::{AudioFile, FileType, TaggedFile};
use lofty::mp4::{Mp4Codec, Mp4File};
use lofty::probe::Probe;

use crate::cover::has_embedded_cover;

use parse::{SourceInfo, extract};
#[cfg(not(target_family = "wasm"))]
pub(crate) use text::{detect_lyrics_format, lrc_language};

/// A reader that can be read and seeked. Files, cursors and browser buffers all satisfy it.
pub trait ReadSeek: Read + Seek {}
impl<T: Read + Seek + ?Sized> ReadSeek for T {}

/// What a music file says about itself.
#[derive(Clone, Debug, PartialEq)]
pub struct FileMeta {
    pub track: RemoteTrack,
    pub embedded_cover: bool,
    pub embedded_lyrics: Vec<RawLyrics>,
}

/// Reads tags and audio properties without touching the file system.
pub fn read(src: &mut dyn ReadSeek, name: &str) -> Result<FileMeta, CoreError> {
    let size_bytes = stream_len(&mut *src);
    let info = SourceInfo {
        size_bytes,
        path: None,
        modified_at: None,
    };
    read_source(src, name, info)
}

/// Reads tags and audio properties from a file on disk.
#[cfg(not(target_family = "wasm"))]
pub fn read_file(path: &Path) -> Result<FileMeta, CoreError> {
    let mut file = std::fs::File::open(path).map_err(|error| map_io_error(&error))?;
    let metadata = file.metadata().map_err(|error| map_io_error(&error))?;
    let modified_at = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok());
    let path_string = path.to_string_lossy().into_owned();
    let name = path
        .file_name()
        .map(|part| part.to_string_lossy().into_owned())
        .unwrap_or_else(|| path_string.clone());
    let info = SourceInfo {
        size_bytes: Some(metadata.len()),
        path: Some(path_string),
        modified_at,
    };
    let meta = read_source(&mut file, &name, info)?;
    check_unchanged(path, &metadata)?;
    Ok(meta)
}

// Reopen the path for the final stamp. A tag editor can replace the file while the old handle remains valid.
#[cfg(not(target_family = "wasm"))]
fn check_unchanged(path: &Path, before: &std::fs::Metadata) -> Result<(), CoreError> {
    let after = std::fs::metadata(path).map_err(|error| map_io_error(&error))?;
    if before.len() != after.len() || before.modified().ok() != after.modified().ok() {
        return Err(CoreError::new(
            ErrorCode::Conflict,
            "audio file changed while reading tags",
        ));
    }
    Ok(())
}

fn read_source(src: &mut dyn ReadSeek, name: &str, mut info: SourceInfo) -> Result<FileMeta, CoreError> {
    if info.size_bytes.is_none() {
        info.size_bytes = stream_len(&mut *src);
    }
    src.seek(SeekFrom::Start(0)).map_err(|error| map_io_error(&error))?;

    let options = ParseOptions::new()
        .read_properties(true)
        .read_tags(true)
        .read_cover_art(false);
    let parsed: (TaggedFile, Option<FileType>, Option<Mp4Codec>) = {
        let mut buffered = BufReader::with_capacity(16 * 1024, &mut *src);
        let probe = Probe::new(&mut buffered)
            .options(options)
            .guess_file_type()
            .map_err(|error| map_io_error(&error))?;
        let file_type = probe.file_type();
        if file_type == Some(FileType::Mp4) {
            let inner = probe.into_inner();
            inner.seek(SeekFrom::Start(0)).map_err(|error| map_io_error(&error))?;
            let mp4 = Mp4File::read_from(inner, options).map_err(map_lofty_error)?;
            let codec = mp4.properties().codec();
            (TaggedFile::from(mp4), file_type, codec)
        } else {
            let tagged = probe.read().map_err(map_lofty_error)?;
            (tagged, file_type, None)
        }
    };
    let (tagged, file_type, mp4_codec) = parsed;
    let Some(file_type) = file_type else {
        return Err(CoreError::new(
            ErrorCode::Unsupported,
            "could not determine the audio format",
        ));
    };

    let embedded_cover = if src.seek(SeekFrom::Start(0)).is_ok() {
        has_embedded_cover(&mut *src, file_type)
    } else {
        false
    };
    let (track, embedded_lyrics) = extract(&tagged, name, file_type, mp4_codec, info);
    Ok(FileMeta {
        track,
        embedded_cover,
        embedded_lyrics,
    })
}

fn stream_len(src: &mut dyn ReadSeek) -> Option<u64> {
    let position = src.stream_position().ok()?;
    let length = src.seek(SeekFrom::End(0)).ok()?;
    src.seek(SeekFrom::Start(position)).ok()?;
    Some(length)
}

pub(crate) fn map_io_error(error: &std::io::Error) -> CoreError {
    match error.kind() {
        std::io::ErrorKind::NotFound => CoreError::new(ErrorCode::NotFound, "file was not found"),
        std::io::ErrorKind::PermissionDenied => CoreError::new(ErrorCode::PermissionDenied, "file cannot be read"),
        std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::InvalidData => {
            CoreError::new(ErrorCode::Corrupt, "file data is incomplete or damaged")
        }
        _ => CoreError::new(ErrorCode::Internal, "the file could not be read"),
    }
}

pub(crate) fn map_lofty_error(error: FileParseError) -> CoreError {
    let unknown = error.is_unknown_format();
    let mut source = std::error::Error::source(&error);
    while let Some(current) = source {
        if let Some(io) = current.downcast_ref::<std::io::Error>() {
            return map_io_error(io);
        }
        source = std::error::Error::source(current);
    }
    if unknown {
        CoreError::new(ErrorCode::Unsupported, "not a supported audio file")
    } else {
        CoreError::new(ErrorCode::Corrupt, "could not read audio metadata")
    }
}

/// Marks the tracks of a folder that form a compilation.
///
/// An album without an album artist by three or more distinct track artists is a compilation. A tag that says
/// otherwise wins.
pub fn mark_compilations(folder: &mut [RemoteTrack]) {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, track) in folder.iter().enumerate() {
        if let Some(album) = track.album.as_deref().map(str::trim).filter(|album| !album.is_empty()) {
            groups.entry(album.to_lowercase()).or_default().push(index);
        }
    }
    for indexes in groups.values() {
        let mut explicit: Option<bool> = None;
        let mut mixed = false;
        for &index in indexes {
            if let Some(flag) = folder[index].compilation {
                match explicit {
                    None => explicit = Some(flag),
                    Some(previous) if previous != flag => mixed = true,
                    Some(_) => {}
                }
            }
        }
        let inferred = {
            let mut artists: BTreeSet<String> = BTreeSet::new();
            let mut has_album_artist = false;
            for &index in indexes {
                let track = &folder[index];
                if track
                    .album_artist
                    .as_deref()
                    .is_some_and(|artist| !artist.trim().is_empty())
                {
                    has_album_artist = true;
                }
                for artist in &track.artists {
                    let name = artist.trim();
                    if !name.is_empty() {
                        artists.insert(name.to_lowercase());
                    }
                }
            }
            !has_album_artist && artists.len() >= 3
        };
        let fill = if mixed {
            None
        } else if let Some(flag) = explicit {
            Some(flag)
        } else {
            Some(inferred)
        };
        if let Some(value) = fill {
            for &index in indexes {
                if folder[index].compilation.is_none() {
                    folder[index].compilation = Some(value);
                }
            }
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn changed_file_is_retried_instead_of_saving_stale_tags() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("track.flac");
    std::fs::write(&path, b"before").unwrap();
    let before = std::fs::metadata(&path).unwrap();
    check_unchanged(&path, &before).unwrap();
    std::fs::write(&path, b"updated").unwrap();
    assert_eq!(check_unchanged(&path, &before).unwrap_err().code, ErrorCode::Conflict);
}

//! Writing tags into downloads.

#[cfg(not(target_family = "wasm"))]
mod atomic;
#[cfg(not(target_family = "wasm"))]
mod picture;
#[cfg(not(target_family = "wasm"))]
mod tag;

#[cfg(not(target_family = "wasm"))]
use std::path::Path;

#[cfg(not(target_family = "wasm"))]
use au_contracts::error::{CoreError, ErrorCode};
#[cfg(not(target_family = "wasm"))]
use au_contracts::lyrics::RawLyrics;
#[cfg(not(target_family = "wasm"))]
use au_contracts::provider::RemoteTrack;
#[cfg(not(target_family = "wasm"))]
use lofty::config::WriteOptions;
#[cfg(not(target_family = "wasm"))]
use lofty::error::FileEncodingError;
#[cfg(not(target_family = "wasm"))]
use lofty::file::{AudioFile, TaggedFileExt};

#[cfg(not(target_family = "wasm"))]
use crate::read::{map_io_error, map_lofty_error};

/// Writes a downloaded file's metadata, cover and lyrics into its tags.
///
/// # Who may call this
///
/// Only the download pipeline may call this, for a file it downloaded itself from a remote source into
/// Aurestia's own downloads folder. Never call it on a file of a local source (`SourceKind::Local`) or on any
/// other file the user owns: Aurestia does not rewrite tags of music that is not its own download.
///
/// # What it does
///
/// The work happens on a copy beside `path`: the copy is written, flushed to disk and only then renamed over
/// `path`. If any step fails, the original file is left as it was and the copy is removed. `cover` is embedded
/// as a JPEG whose longest side is at most 1200 px. LRC and plain lyrics go into the tag field players read;
/// TTML lyrics go beside the file as `<stem>.ttml`. Native only; not available on wasm.
#[cfg(not(target_family = "wasm"))]
pub fn write_tags(
    path: &Path,
    track: &RemoteTrack,
    cover: Option<&[u8]>,
    lyrics: &[RawLyrics],
) -> Result<(), CoreError> {
    let cover_jpeg = cover.map(picture::cover_jpeg).transpose()?;
    let ttml = tag::ttml_sidecar(lyrics);

    let mut temp = atomic::copy_beside(path).map_err(|error| map_io_error(&error))?;
    {
        let file = temp
            .file_mut()
            .ok_or_else(|| CoreError::new(ErrorCode::Internal, "temporary file is closed"))?;
        let mut tagged = lofty::read_from(&mut *file).map_err(map_lofty_error)?;
        let tag_type = tagged.primary_tag_type();
        if !tagged.tag_support(tag_type).is_writable() {
            return Err(CoreError::new(
                ErrorCode::Unsupported,
                "this audio format cannot store tags",
            ));
        }
        tagged.clear();
        let _ = tagged.insert_tag(tag::build(tag_type, track, cover_jpeg.as_deref(), lyrics));
        tagged
            .save_to(&mut *file, WriteOptions::default().preferred_padding(0))
            .map_err(map_encode_error)?;
    }
    temp.sync_all().map_err(|error| map_io_error(&error))?;

    if let Some(body) = ttml {
        atomic::write_file(&path.with_extension("ttml"), body.as_bytes()).map_err(|error| map_io_error(&error))?;
    }
    temp.commit(path).map_err(|error| map_io_error(&error))?;
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
fn map_encode_error(error: FileEncodingError) -> CoreError {
    if error.is_unsupported_tag() {
        return CoreError::new(ErrorCode::Unsupported, "this audio format cannot store these tags");
    }
    let mut source = std::error::Error::source(&error);
    while let Some(current) = source {
        if let Some(io) = current.downcast_ref::<std::io::Error>() {
            return map_io_error(io);
        }
        source = std::error::Error::source(current);
    }
    CoreError::new(ErrorCode::Internal, "could not write audio tags")
}

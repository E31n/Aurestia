//! Paths are checked as portable names, even on systems where Windows aliases are distinct.

use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};

use zip::unstable::read::ZipIterable;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipReadOptions, ZipWriter};

use super::{Folder, PackError};

const MAX_FILES: usize = 500;
/// Enough for a character with a few long videos.
pub const MAX_BYTES: u64 = 256 * 1024 * 1024;

pub(super) fn path(name: &str) -> Result<(), PackError> {
    if name.len() > 200
        || name.contains(['\\', ':', '<', '>', '"', '|', '?', '*'])
        || name.chars().any(char::is_control)
    {
        return Err(PackError::UnsafePath);
    }
    for part in name.split('/') {
        let stem = part
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || stem
                .strip_prefix("COM")
                .or_else(|| stem.strip_prefix("LPT"))
                .is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                });
        if part.is_empty() || part.starts_with(' ') || part.ends_with([' ', '.']) || device {
            return Err(PackError::UnsafePath);
        }
    }
    Ok(())
}

#[derive(Default)]
struct Names {
    entries: BTreeSet<String>,
    folders: BTreeSet<String>,
    files: BTreeSet<String>,
}

impl Names {
    fn insert(&mut self, name: &str, directory: bool) -> Result<(), PackError> {
        path(name)?;
        let key = name.to_uppercase();
        if !self.entries.insert(key.clone()) || (!directory && self.folders.contains(&key)) {
            return Err(PackError::Duplicate);
        }
        for (i, _) in key.match_indices('/') {
            if self.files.contains(&key[..i]) {
                return Err(PackError::Duplicate);
            }
            self.folders.insert(key[..i].to_owned());
        }
        if directory {
            self.folders.insert(key);
        } else {
            self.files.insert(key);
        }
        if self.files.len() > MAX_FILES {
            return Err(PackError::TooManyFiles);
        }
        Ok(())
    }
}

pub(super) fn read(bytes: &[u8]) -> Result<Folder, PackError> {
    // An indexed reader can fold duplicate names and allocate for every entry before we can count them.
    let mut archive =
        ZipIterable::try_new(Cursor::new(bytes), Default::default()).map_err(|_| PackError::InvalidZip)?;
    if archive.len() > MAX_FILES * 2 {
        return Err(PackError::TooManyFiles);
    }
    let mut names = Names::default();
    let mut files = Folder::new();
    let mut remaining = MAX_BYTES;
    let mut reader = Cursor::new(bytes);
    for entry in archive.files().map_err(|_| PackError::InvalidZip)? {
        let entry = entry.map_err(|_| PackError::InvalidZip)?;
        if entry.is_symlink() {
            return Err(PackError::Symlink);
        }
        if entry.encrypted()
            || !matches!(
                entry.unix_mode().unwrap_or_default() & 0o170000,
                0 | 0o040000 | 0o100000
            )
        {
            return Err(PackError::InvalidZip);
        }
        let raw = std::str::from_utf8(entry.name_raw()).map_err(|_| PackError::UnsafePath)?;
        let directory = entry.is_dir();
        let name = raw.strip_suffix('/').unwrap_or(raw).to_owned();
        names.insert(&name, directory)?;
        let size = entry.size();
        if size > remaining {
            return Err(PackError::TooLarge);
        }
        let options = ZipReadOptions::new().enforce_header_consistency(true);
        let file = entry
            .with_reader(&mut reader, options)
            .map_err(|_| PackError::InvalidZip)?;
        let mut body = Vec::new();
        file.take(remaining + 1)
            .read_to_end(&mut body)
            .map_err(|_| PackError::InvalidZip)?;
        remaining = remaining.checked_sub(body.len() as u64).ok_or(PackError::TooLarge)?;
        if size != body.len() as u64 || (directory && size != 0) {
            return Err(PackError::InvalidZip);
        }
        if !directory {
            files.insert(name, body);
        }
    }
    Ok(files)
}

pub(super) fn check(files: &Folder) -> Result<(), PackError> {
    let mut names = Names::default();
    let mut remaining = MAX_BYTES;
    for (name, data) in files {
        names.insert(name, false)?;
        remaining = remaining.checked_sub(data.len() as u64).ok_or(PackError::TooLarge)?;
    }
    Ok(())
}

pub(super) fn write(files: Folder) -> Result<Vec<u8>, PackError> {
    check(&files)?;
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        // Pictures, videos and sounds are compressed already.
        let method = if name.starts_with("media/") {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        writer
            .start_file(name, SimpleFileOptions::default().compression_method(method))
            .map_err(|_| PackError::InvalidZip)?;
        writer.write_all(&data).map_err(|_| PackError::InvalidZip)?;
    }
    Ok(writer.finish().map_err(|_| PackError::InvalidZip)?.into_inner())
}

//! Reading a widget archive without trusting a single byte of it.

use std::collections::BTreeSet;
use std::io::{Cursor, Read};

use au_contracts::error::{CoreError, ErrorCode};
use zip::ZipArchive;

use super::{MAX_ENTRIES, MAX_FILES, MAX_UNPACKED_BYTES, StagedFile};

pub(super) fn unpack_zip(bytes: &[u8]) -> Result<Vec<StagedFile>, CoreError> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid("the widget is not a readable zip archive"))?;
    if archive.len() > MAX_ENTRIES {
        return Err(invalid("the archive has too many entries"));
    }
    let mut guard = PathGuard::new();
    let mut files: Vec<StagedFile> = Vec::new();
    let mut total: u64 = 0;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|_| invalid("the archive has an unreadable entry"))?;
        if entry.encrypted() {
            return Err(invalid("the archive has an encrypted entry"));
        }
        if entry.is_symlink() {
            return Err(invalid("the archive contains a link"));
        }
        if let Some(mode) = entry.unix_mode() {
            let kind = mode & 0o170000;
            if kind != 0 && kind != 0o100000 && kind != 0o040000 {
                return Err(invalid("the archive contains something other than a file or a folder"));
            }
        }
        let name = std::str::from_utf8(entry.name_raw())
            .map_err(|_| invalid("the archive has a file name that is not UTF-8"))?
            .to_string();
        let path = safe_path(&name)?;
        if entry.is_dir() {
            guard.add_dir(&path)?;
            continue;
        }
        if files.len() >= MAX_FILES {
            return Err(invalid(format!("the widget has more than {MAX_FILES} files")));
        }
        let mut data = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            let read = entry
                .read(&mut buffer)
                .map_err(|_| invalid(format!("the archive entry {path} cannot be read")))?;
            if read == 0 {
                break;
            }
            total = total.saturating_add(read as u64);
            if total > MAX_UNPACKED_BYTES {
                return Err(invalid("the widget is larger than 2 MB unpacked"));
            }
            data.extend_from_slice(&buffer[..read]);
        }
        guard.add_file(&path)?;
        files.push(StagedFile { path, bytes: data });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// A relative path that stays inside its widget folder on every platform.
pub(super) fn safe_path(raw: &str) -> Result<String, CoreError> {
    if raw.is_empty() {
        return Err(invalid("the widget has an empty file name"));
    }
    if raw.chars().any(char::is_control) {
        return Err(invalid("the widget has a control character in a file name"));
    }
    if raw.starts_with('/') {
        return Err(invalid("the widget has an absolute path"));
    }
    if raw.contains('\\') {
        return Err(invalid("the widget has a backslash in a file name"));
    }
    if raw.contains(':') {
        return Err(invalid("the widget has a drive letter or a colon in a file name"));
    }
    let trimmed = raw.strip_suffix('/').unwrap_or(raw);
    if trimmed.is_empty() {
        return Err(invalid("the widget has an empty file name"));
    }
    if trimmed.len() > 200 {
        return Err(invalid("the widget has a file name that is too long"));
    }
    for part in trimmed.split('/') {
        if part.is_empty() {
            return Err(invalid("the widget has a path with an empty part"));
        }
        if part == ".." {
            return Err(invalid("the widget has a `..` in a path"));
        }
        if part == "." {
            return Err(invalid("the widget has a `.` in a path"));
        }
        if part.starts_with(' ') || part.ends_with(' ') || part.ends_with('.') {
            return Err(invalid("the widget has a file name that Windows cannot keep"));
        }
        if part.chars().any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*')) {
            return Err(invalid(
                "the widget has a file name with a character Windows cannot use",
            ));
        }
        if crate::manifest::is_device_name(part) {
            return Err(invalid(format!("the widget has a device name in a file name: {part}")));
        }
    }
    Ok(trimmed.to_string())
}

/// Refuses two entries that name the same place, also when they differ only in case, or a file and a folder that
/// claim the same name.
pub(super) struct PathGuard {
    files: BTreeSet<String>,
    dirs: BTreeSet<String>,
}

impl PathGuard {
    pub(super) fn new() -> Self {
        Self {
            files: BTreeSet::new(),
            dirs: BTreeSet::new(),
        }
    }

    pub(super) fn add_dir(&mut self, path: &str) -> Result<(), CoreError> {
        let key = key(path);
        if self.files.contains(&key) {
            return Err(invalid(format!(
                "the widget has two entries with the same name: {path}"
            )));
        }
        self.add_parents(path)?;
        self.dirs.insert(key);
        Ok(())
    }

    pub(super) fn add_file(&mut self, path: &str) -> Result<(), CoreError> {
        let key = key(path);
        if self.files.contains(&key) || self.dirs.contains(&key) {
            return Err(invalid(format!(
                "the widget has two entries with the same name: {path}"
            )));
        }
        self.add_parents(path)?;
        self.files.insert(key);
        Ok(())
    }

    fn add_parents(&mut self, path: &str) -> Result<(), CoreError> {
        let mut parent = path;
        while let Some((upper, _)) = parent.rsplit_once('/') {
            let parent_key = key(upper);
            if self.files.contains(&parent_key) {
                return Err(invalid(format!(
                    "the widget has two entries with the same name: {path}"
                )));
            }
            self.dirs.insert(parent_key);
            parent = upper;
        }
        Ok(())
    }
}

fn key(path: &str) -> String {
    path.to_lowercase()
}

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}

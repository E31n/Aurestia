//! Copies and sidecar files that are written beside their target and renamed into place.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// A temporary file beside its target. Dropping it before [`TempFile::commit`] removes it.
pub(super) struct TempFile {
    path: PathBuf,
    file: Option<File>,
    keep: bool,
}

impl TempFile {
    pub(super) fn create(target: &Path) -> io::Result<Self> {
        let parent = target
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let name = target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".to_string());
        for _ in 0..1024u32 {
            let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".{name}.{}-{serial}.tmp", std::process::id()));
            match OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(file) => {
                    return Ok(Self {
                        path,
                        file: Some(file),
                        keep: false,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not create a temporary file beside the target",
        ))
    }

    pub(super) fn file_mut(&mut self) -> Option<&mut File> {
        self.file.as_mut()
    }

    pub(super) fn sync_all(&self) -> io::Result<()> {
        match &self.file {
            Some(file) => file.sync_all(),
            None => Err(io::Error::other("temporary file is closed")),
        }
    }

    pub(super) fn commit(mut self, target: &Path) -> io::Result<()> {
        self.file = None;
        fs::rename(&self.path, target)?;
        self.keep = true;
        Ok(())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if !self.keep {
            self.file = None;
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Copies `source` to a temporary file beside it, ready for tags to be written.
pub(super) fn copy_beside(source: &Path) -> io::Result<TempFile> {
    let mut input = File::open(source)?;
    let mut temp = TempFile::create(source)?;
    {
        let file = temp
            .file_mut()
            .ok_or_else(|| io::Error::other("temporary file is closed"))?;
        io::copy(&mut input, file)?;
        file.seek(SeekFrom::Start(0))?;
    }
    Ok(temp)
}

/// Writes `bytes` to a temporary file beside `target`, flushes it and renames it over `target`.
pub(super) fn write_file(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut temp = TempFile::create(target)?;
    {
        let file = temp
            .file_mut()
            .ok_or_else(|| io::Error::other("temporary file is closed"))?;
        file.write_all(bytes)?;
    }
    temp.sync_all()?;
    temp.commit(target)
}

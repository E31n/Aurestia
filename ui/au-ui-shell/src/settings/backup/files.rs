//! File access runs on a worker. The engine owns the JSON format and validation.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::Path;

use au_contracts::platform::Private;

const LIMIT: usize = 2 * 1024 * 1024;

pub(super) fn read(path: &Path) -> io::Result<Private> {
    // Reject pipes and devices before attempting an open that could block indefinitely.
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() || metadata.len() > LIMIT as u64 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // The file can grow or be replaced after the metadata lookup.
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    File::open(path)?.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    String::from_utf8(bytes)
        .map(Private::new)
        .map_err(|_| io::ErrorKind::InvalidData.into())
}

pub(super) fn write(path: &Path, data: &Private) -> io::Result<()> {
    let bytes = data.expose().as_bytes();
    if bytes.len() > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // Never truncate an existing file, even if it appeared after the save dialog.
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

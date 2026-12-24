//! The secrets file, readable only by the current user.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use au_contracts::error::{CoreError, ErrorCode};

const TEMP_PREFIX: &str = ".secrets-tmp-";
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

pub(crate) struct SecretFile {
    path: PathBuf,
}

impl SecretFile {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn get(&self, key: &str) -> Result<Option<String>, CoreError> {
        let map = self.read()?;
        Ok(map.get(key).cloned())
    }

    pub(crate) fn set(&self, key: &str, value: &str) -> Result<(), CoreError> {
        let mut map = self.read()?;
        map.insert(key.to_owned(), value.to_owned());
        self.write(&map)
    }

    pub(crate) fn delete(&self, key: &str) -> Result<(), CoreError> {
        let mut map = self.read()?;
        if map.remove(key).is_none() {
            return Ok(());
        }
        self.write(&map)
    }

    fn read(&self) -> Result<BTreeMap<String, String>, CoreError> {
        match std::fs::read(&self.path) {
            Ok(bytes) if bytes.is_empty() => Ok(BTreeMap::new()),
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| CoreError::new(ErrorCode::Corrupt, "the secrets file is damaged")),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(err) => Err(file_error(&err)),
        }
    }

    fn write(&self, map: &BTreeMap<String, String>) -> Result<(), CoreError> {
        let bytes = serde_json::to_vec(map)
            .map_err(|_| CoreError::new(ErrorCode::Internal, "a secret could not be saved"))?;
        let parent = self
            .path
            .parent()
            .ok_or_else(|| CoreError::new(ErrorCode::Internal, "a secret could not be saved"))?;
        std::fs::create_dir_all(parent).map_err(|err| file_error(&err))?;
        let temp = parent.join(temp_name());
        let written = write_private(&temp, &bytes);
        if let Err(err) = written {
            let _ = std::fs::remove_file(&temp);
            return Err(err);
        }
        if let Err(err) = std::fs::rename(&temp, &self.path) {
            let _ = std::fs::remove_file(&temp);
            return Err(file_error(&err));
        }
        Ok(())
    }
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|err| file_error(&err))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|err| file_error(&err))?;
    file.write_all(bytes).map_err(|err| file_error(&err))?;
    file.sync_all().map_err(|err| file_error(&err))?;
    Ok(())
}

#[cfg(windows)]
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    let empty = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|err| file_error(&err))?;
    drop(empty);
    crate::paths::win_acl::SecurityDescriptor::user_only("FA")?.apply_to_file(path)?;
    let mut file = OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(path)
        .map_err(|err| file_error(&err))?;
    file.write_all(bytes).map_err(|err| file_error(&err))?;
    file.sync_all().map_err(|err| file_error(&err))?;
    Ok(())
}

fn temp_name() -> String {
    let count = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!("{TEMP_PREFIX}{}-{nanos}-{count}", std::process::id())
}

fn file_error(err: &std::io::Error) -> CoreError {
    match err.kind() {
        std::io::ErrorKind::PermissionDenied => CoreError::new(
            ErrorCode::PermissionDenied,
            "the app is not allowed to use its secrets file",
        ),
        std::io::ErrorKind::StorageFull => CoreError::new(ErrorCode::StorageFull, "the disk is full"),
        _ => CoreError::new(ErrorCode::Internal, "the secrets file could not be used"),
    }
}

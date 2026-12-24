//! The app's own files on a disk.

use std::ffi::OsStr;
use std::io::{ErrorKind, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use au_contracts::platform::{Dirs, FileInfo, Files};
use au_contracts::rt::BoxFut;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use super::Paths;

const TEMP_PREFIX: &str = ".aurestia-tmp-";
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// The app's files on a real disk. Every path must lie inside one of [`Dirs`].
#[derive(Clone)]
pub struct DiskFiles {
    dirs: Dirs,
}

struct Target {
    root: PathBuf,
    rel: PathBuf,
    path: PathBuf,
}

impl Target {
    fn is_root(&self) -> bool {
        self.rel.as_os_str().is_empty()
    }
}

impl DiskFiles {
    pub fn new(dirs: Dirs) -> Self {
        Self { dirs }
    }

    pub fn from_paths(paths: &Paths) -> Self {
        Self {
            dirs: super::dirs_from(paths),
        }
    }

    fn resolve(&self, raw: &str) -> Result<Target, CoreError> {
        if raw.is_empty() || raw.contains('\0') {
            return Err(not_found());
        }
        let raw_path = Path::new(raw);
        if raw_path.components().any(|part| matches!(part, Component::ParentDir)) {
            return Err(not_found());
        }

        let mut best: Option<(PathBuf, PathBuf, usize)> = None;
        for root in [&self.dirs.data, &self.dirs.cache, &self.dirs.logs] {
            let root_path = Path::new(root);
            let Ok(rel) = raw_path.strip_prefix(root_path) else {
                continue;
            };
            let mut clean = PathBuf::new();
            for part in rel.components() {
                match part {
                    Component::Normal(name) => {
                        validate_name(name)?;
                        clean.push(name);
                    }
                    Component::CurDir => {}
                    _ => return Err(not_found()),
                }
            }
            let depth = root_path.components().count();
            if best.as_ref().is_none_or(|(_, _, best_depth)| depth > *best_depth) {
                best = Some((root_path.to_path_buf(), clean, depth));
            }
        }

        let Some((root, rel, _)) = best else {
            return Err(not_found());
        };
        let path = if rel.as_os_str().is_empty() {
            root.clone()
        } else {
            root.join(&rel)
        };
        Ok(Target { root, rel, path })
    }

    async fn read_bytes(&self, raw: &str) -> Result<Vec<u8>, CoreError> {
        let target = self.resolve(raw)?;
        if target.is_root() {
            return Err(invalid_folder());
        }
        let canon_root = canonical_root(&target.root, false).await?;
        ensure_inside(&canon_root, &target.path).await?;
        let meta = tokio::fs::metadata(&target.path).await.map_err(|err| map_io(&err))?;
        if meta.is_dir() {
            return Err(invalid_folder());
        }
        tokio::fs::read(&target.path).await.map_err(|err| map_io(&err))
    }

    async fn read_range(&self, raw: &str, start: u64, len: u32) -> Result<Vec<u8>, CoreError> {
        let target = self.resolve(raw)?;
        if target.is_root() {
            return Err(invalid_folder());
        }
        let canon_root = canonical_root(&target.root, false).await?;
        ensure_inside(&canon_root, &target.path).await?;
        let meta = tokio::fs::metadata(&target.path).await.map_err(|err| map_io(&err))?;
        if meta.is_dir() {
            return Err(invalid_folder());
        }
        let mut file = tokio::fs::File::open(&target.path)
            .await
            .map_err(|err| map_io(&err))?;
        if start > 0 {
            file.seek(SeekFrom::Start(start))
                .await
                .map_err(|err| map_io(&err))?;
        }
        let mut out = Vec::new();
        file.take(u64::from(len))
            .read_to_end(&mut out)
            .await
            .map_err(|err| map_io(&err))?;
        Ok(out)
    }

    async fn write_bytes(&self, raw: &str, bytes: &[u8]) -> Result<(), CoreError> {
        let target = self.resolve(raw)?;
        if target.is_root() {
            return Err(invalid_folder());
        }
        let canon_root = canonical_root(&target.root, true).await?;
        ensure_inside(&canon_root, &target.path).await?;
        if let Ok(meta) = tokio::fs::symlink_metadata(&target.path).await
            && meta.is_dir()
        {
            return Err(invalid_folder());
        }
        let parent = target.path.parent().ok_or_else(not_found)?;
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|err| map_io(&err))?;
        ensure_inside(&canon_root, parent).await?;
        write_atomic(&target.path, bytes).await
    }

    async fn append_bytes(&self, raw: &str, bytes: &[u8]) -> Result<u64, CoreError> {
        let target = self.resolve(raw)?;
        if target.is_root() {
            return Err(invalid_folder());
        }
        let canon_root = canonical_root(&target.root, true).await?;
        ensure_inside(&canon_root, &target.path).await?;
        if let Ok(meta) = tokio::fs::symlink_metadata(&target.path).await
            && meta.is_dir()
        {
            return Err(invalid_folder());
        }
        let parent = target.path.parent().ok_or_else(not_found)?;
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|err| map_io(&err))?;
        ensure_inside(&canon_root, parent).await?;
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&target.path)
            .await
            .map_err(|err| map_io(&err))?;
        file.write_all(bytes).await.map_err(|err| map_io(&err))?;
        file.flush().await.map_err(|err| map_io(&err))?;
        let length = file.metadata().await.map_err(|err| map_io(&err))?.len();
        Ok(length)
    }

    async fn rename_path(&self, from: &str, to: &str) -> Result<(), CoreError> {
        let from = self.resolve(from)?;
        let to = self.resolve(to)?;
        if from.is_root() || to.is_root() {
            return Err(invalid_folder());
        }
        let canon_from_root = canonical_root(&from.root, false).await?;
        ensure_inside(&canon_from_root, &from.path).await?;
        tokio::fs::symlink_metadata(&from.path)
            .await
            .map_err(|err| map_io(&err))?;

        let canon_to_root = canonical_root(&to.root, true).await?;
        ensure_inside(&canon_to_root, &to.path).await?;
        let parent = to.path.parent().ok_or_else(not_found)?;
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|err| map_io(&err))?;
        ensure_inside(&canon_to_root, parent).await?;
        tokio::fs::rename(&from.path, &to.path)
            .await
            .map_err(|err| map_io(&err))
    }

    async fn remove_path(&self, raw: &str) -> Result<(), CoreError> {
        let target = self.resolve(raw)?;
        if target.is_root() {
            return Err(invalid_folder());
        }
        let canon_root = canonical_root(&target.root, false).await?;
        ensure_inside(&canon_root, &target.path).await?;
        let meta = tokio::fs::symlink_metadata(&target.path)
            .await
            .map_err(|err| map_io(&err))?;
        if meta.is_dir() {
            tokio::fs::remove_dir_all(&target.path)
                .await
                .map_err(|err| map_io(&err))
        } else {
            tokio::fs::remove_file(&target.path)
                .await
                .map_err(|err| map_io(&err))
        }
    }

    async fn list_folder(&self, raw: &str) -> Result<Vec<FileInfo>, CoreError> {
        let target = self.resolve(raw)?;
        let canon_root = match canonical_root(&target.root, false).await {
            Ok(root) => root,
            Err(err) if err.code == ErrorCode::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        ensure_inside(&canon_root, &target.path).await?;
        let meta = match tokio::fs::metadata(&target.path).await {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(map_io(&err)),
        };
        if !meta.is_dir() {
            return Err(invalid_input("this is not a folder"));
        }
        let mut entries = tokio::fs::read_dir(&target.path)
            .await
            .map_err(|err| map_io(&err))?;
        let mut found = Vec::new();
        while let Some(entry) = entries.next_entry().await.map_err(|err| map_io(&err))? {
            let name = entry.file_name();
            let Some(text) = name.to_str() else {
                continue;
            };
            if text.starts_with(TEMP_PREFIX) {
                continue;
            }
            let Ok(meta) = entry.metadata().await else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            found.push(FileInfo {
                name: text.to_owned(),
                folder: meta.is_dir(),
                bytes: if meta.is_dir() { 0 } else { meta.len() },
                modified_at: modified_ms(meta.modified().ok()),
            });
        }
        found.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(found)
    }
}

impl Files for DiskFiles {
    fn read<'a>(&'a self, path: &'a str) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        Box::pin(async move { self.read_bytes(path).await })
    }

    fn read_at<'a>(&'a self, path: &'a str, start: u64, len: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        Box::pin(async move { self.read_range(path, start, len).await })
    }

    fn write<'a>(&'a self, path: &'a str, bytes: Vec<u8>) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move { self.write_bytes(path, &bytes).await })
    }

    fn append<'a>(&'a self, path: &'a str, bytes: Vec<u8>) -> BoxFut<'a, Result<u64, CoreError>> {
        Box::pin(async move { self.append_bytes(path, &bytes).await })
    }

    fn rename<'a>(&'a self, from: &'a str, to: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move { self.rename_path(from, to).await })
    }

    fn remove<'a>(&'a self, path: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move { self.remove_path(path).await })
    }

    fn list<'a>(&'a self, folder: &'a str) -> BoxFut<'a, Result<Vec<FileInfo>, CoreError>> {
        Box::pin(async move { self.list_folder(folder).await })
    }
}

async fn canonical_root(root: &Path, create: bool) -> Result<PathBuf, CoreError> {
    if create {
        tokio::fs::create_dir_all(root)
            .await
            .map_err(|err| map_io(&err))?;
    }
    tokio::fs::canonicalize(root).await.map_err(|err| map_io(&err))
}

/// Refuses links along the path that would lead outside `canon_root`.
async fn ensure_inside(canon_root: &Path, path: &Path) -> Result<(), CoreError> {
    match tokio::fs::symlink_metadata(path).await {
        Ok(_) => {
            let resolved = tokio::fs::canonicalize(path).await.map_err(|err| map_io(&err))?;
            if resolved.starts_with(canon_root) {
                Ok(())
            } else {
                Err(not_found())
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            let mut probe = path.parent();
            while let Some(dir) = probe {
                match tokio::fs::symlink_metadata(dir).await {
                    Ok(_) => {
                        let resolved = tokio::fs::canonicalize(dir).await.map_err(|err| map_io(&err))?;
                        return if resolved.starts_with(canon_root) {
                            Ok(())
                        } else {
                            Err(not_found())
                        };
                    }
                    Err(err) if err.kind() == ErrorKind::NotFound => probe = dir.parent(),
                    Err(err) => return Err(map_io(&err)),
                }
            }
            Err(not_found())
        }
        Err(err) => Err(map_io(&err)),
    }
}

async fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    let parent = target.parent().ok_or_else(not_found)?;
    let temp = parent.join(temp_name());
    let written = write_temp(&temp, bytes).await;
    if let Err(err) = written {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(err);
    }
    if let Err(err) = tokio::fs::rename(&temp, target).await {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(map_io(&err));
    }
    Ok(())
}

async fn write_temp(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .await
        .map_err(|err| map_io(&err))?;
    file.write_all(bytes).await.map_err(|err| map_io(&err))?;
    file.flush().await.map_err(|err| map_io(&err))?;
    file.sync_all().await.map_err(|err| map_io(&err))?;
    Ok(())
}

fn temp_name() -> String {
    let count = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!("{TEMP_PREFIX}{}-{nanos}-{count}", std::process::id())
}

fn validate_name(name: &OsStr) -> Result<(), CoreError> {
    let Some(text) = name.to_str() else {
        return Ok(());
    };
    if text == "." || text == ".." || text.contains('\0') {
        return Err(not_found());
    }
    if is_reserved_device(text) {
        return Err(invalid_input("this file name cannot be used"));
    }
    #[cfg(windows)]
    {
        if text
            .chars()
            .any(|ch| matches!(ch, ':' | '<' | '>' | '"' | '|' | '?' | '*'))
            || text.ends_with('.')
            || text.ends_with(' ')
        {
            return Err(invalid_input("this file name cannot be used"));
        }
    }
    #[cfg(not(windows))]
    {
        let bytes = text.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return Err(invalid_input("this file name cannot be used"));
        }
    }
    Ok(())
}

fn is_reserved_device(text: &str) -> bool {
    let trimmed = text.trim_end_matches(|ch| ch == ' ' || ch == '.');
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    let stem = stem.trim_end_matches(' ').to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || (stem.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

fn modified_ms(time: Option<SystemTime>) -> UnixMs {
    time.and_then(|value| value.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |elapsed| {
            UnixMs::try_from(elapsed.as_millis()).unwrap_or(UnixMs::MAX)
        })
}

fn map_io(err: &std::io::Error) -> CoreError {
    match err.kind() {
        ErrorKind::NotFound => not_found(),
        ErrorKind::PermissionDenied => CoreError::new(
            ErrorCode::PermissionDenied,
            "the app is not allowed to touch this file",
        ),
        ErrorKind::AlreadyExists => CoreError::new(ErrorCode::Conflict, "a file with this name already exists"),
        ErrorKind::InvalidInput | ErrorKind::InvalidData => invalid_input("the file path cannot be used"),
        ErrorKind::StorageFull => CoreError::new(ErrorCode::StorageFull, "the disk is full"),
        _ => CoreError::new(ErrorCode::Internal, "the file operation failed"),
    }
}

fn not_found() -> CoreError {
    CoreError::new(ErrorCode::NotFound, "there is no such file")
}

fn invalid_folder() -> CoreError {
    invalid_input("this is a folder")
}

fn invalid_input(message: &'static str) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}

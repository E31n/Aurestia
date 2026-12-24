//! Walking folders without skipping a folder twice or looping through a link.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, UnixMs};

use crate::paths::{self, PreparedRoot};

pub(crate) struct WalkedFile {
    pub item: String,
    pub size: u64,
    pub modified_at: Option<UnixMs>,
    pub native: PathBuf,
}

pub(crate) struct WalkedFolder {
    pub folder_key: String,
    pub files: Vec<WalkedFile>,
    pub folder_has_cover: bool,
}

pub(crate) fn walk_roots(source: SourceId, roots: &[PreparedRoot]) -> Result<Vec<WalkedFolder>, CoreError> {
    let mut folders = Vec::new();
    for root in roots {
        let mut visited: HashSet<PathBuf> = HashSet::new();
        let mut rel_dir = Vec::new();
        walk_dir(
            root,
            root.native.clone(),
            &mut rel_dir,
            &mut visited,
            &mut folders,
        )
        .map_err(|error| map_walk_error(&error).from_source(source))?;
    }
    Ok(folders)
}

fn walk_dir(
    root: &PreparedRoot,
    dir: PathBuf,
    rel_dir: &mut Vec<String>,
    visited: &mut HashSet<PathBuf>,
    folders: &mut Vec<WalkedFolder>,
) -> std::io::Result<()> {
    let identity = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
    if !visited.insert(identity) {
        return Ok(());
    }
    let read_dir = std::fs::read_dir(&dir)?;
    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    for entry in read_dir {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        entries.push((name, entry.path()));
    }
    entries.sort_by_key(|entry| entry.0.clone());
    if entries.iter().any(|(name, _)| paths::is_nomedia_name(name)) {
        return Ok(());
    }

    let mut files: Vec<WalkedFile> = Vec::new();
    let mut folder_has_cover = false;
    for (name, path) in entries {
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if metadata.is_dir() {
            if paths::is_hidden_entry(&name, &metadata) {
                continue;
            }
            rel_dir.push(name);
            walk_dir(root, path, rel_dir, visited, folders)?;
            rel_dir.pop();
        } else if metadata.is_file() {
            if paths::is_hidden_entry(&name, &metadata) {
                continue;
            }
            if paths::is_cover_name(&name) {
                folder_has_cover = true;
                continue;
            }
            if !paths::is_audio_name(&name) {
                continue;
            }
            if metadata.len() < paths::MIN_AUDIO_BYTES {
                continue;
            }
            let mut rel = rel_dir.clone();
            rel.push(name);
            files.push(WalkedFile {
                item: paths::item_id(&root.id, &rel),
                size: metadata.len(),
                modified_at: modified_ms(&metadata),
                native: path,
            });
        }
    }
    if !files.is_empty() {
        let folder_key = if rel_dir.is_empty() {
            root.id.clone()
        } else {
            let root_id = root.id.as_str();
            let rel = rel_dir.join("/");
            format!("{root_id}/{rel}")
        };
        folders.push(WalkedFolder {
            folder_key,
            files,
            folder_has_cover,
        });
    }
    Ok(())
}

fn modified_ms(metadata: &std::fs::Metadata) -> Option<UnixMs> {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
}

fn map_walk_error(error: &std::io::Error) -> CoreError {
    let code = match error.kind() {
        std::io::ErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
        std::io::ErrorKind::NotFound => ErrorCode::NotFound,
        _ => ErrorCode::Internal,
    };
    CoreError::new(code, "cannot read a music folder")
}

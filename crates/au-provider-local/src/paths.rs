//! How a local source names and opens files.

use std::path::{Path, PathBuf};

/// Below this a file is not worth opening as music.
pub(crate) const MIN_AUDIO_BYTES: u64 = 10 * 1024;

#[derive(Clone, Debug)]
pub(crate) struct PreparedRoot {
    pub id: String,
    pub original: PathBuf,
    pub native: PathBuf,
    pub watch: PathBuf,
}

pub(crate) fn prepare_root(id: &str, path: &Path) -> PreparedRoot {
    let watch = absolute_plain(path);
    let native = open_path(&watch);
    PreparedRoot {
        id: id.to_string(),
        original: path.to_path_buf(),
        native,
        watch,
    }
}

/// The absolute path as the user would write it, without any extended prefix.
fn absolute_plain(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            match std::env::current_dir() {
                Ok(cwd) => cwd.join(path),
                Err(_) => path.to_path_buf(),
            }
        };
        let mut out = PathBuf::new();
        let mut depth = 0usize;
        for component in abs.components() {
            match component {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    if depth > 0 {
                        out.pop();
                        depth -= 1;
                    }
                }
                std::path::Component::Prefix(_) | std::path::Component::RootDir => {
                    out.push(component.as_os_str());
                }
                std::path::Component::Normal(name) => {
                    out.push(name);
                    depth += 1;
                }
            }
        }
        if out.as_os_str().is_empty() {
            out.push(".");
        }
        out
    }
    #[cfg(not(windows))]
    {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        }
    }
}

/// Windows needs the extended form to open long names and names with trailing dots unchanged.
fn open_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy().replace('/', "\\");
        if text.starts_with("\\\\?\\") || text.starts_with("\\\\.\\") {
            return PathBuf::from(text);
        }
        if let Some(rest) = text.strip_prefix("\\\\") {
            return PathBuf::from(format!("\\\\?\\UNC\\{rest}"));
        }
        PathBuf::from(format!("\\\\?\\{text}"))
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

/// Joins names exactly as the disk has them.
pub(crate) fn join_relative(base: &Path, rel: &[String]) -> PathBuf {
    let mut path = base.to_path_buf();
    for part in rel {
        path.push(part);
    }
    path
}

pub(crate) fn item_id(root_id: &str, rel: &[String]) -> String {
    let rel = rel.join("/");
    format!("{root_id}/{rel}")
}

/// Turns an item of this source back into the file on disk.
pub(crate) fn item_path(roots: &[PreparedRoot], item: &str) -> Option<PathBuf> {
    let mut best: Option<(&PreparedRoot, &str)> = None;
    for root in roots {
        let Some(rest) = item
            .strip_prefix(root.id.as_str())
            .and_then(|rest| rest.strip_prefix('/'))
        else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        if best.is_none_or(|(current, _)| root.id.len() > current.id.len()) {
            best = Some((root, rest));
        }
    }
    let (root, rest) = best?;
    let mut rel = Vec::new();
    for part in rest.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return None;
        }
        #[cfg(windows)]
        {
            if part.contains('\\') || part.contains(':') {
                return None;
            }
        }
        rel.push(part.to_string());
    }
    Some(join_relative(&root.native, &rel))
}

pub(crate) fn is_hidden_entry(name: &str, metadata: &std::fs::Metadata) -> bool {
    if name.starts_with('.') {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x2 != 0
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        false
    }
}

pub(crate) fn is_nomedia_name(name: &str) -> bool {
    name.trim_end_matches('.').eq_ignore_ascii_case(".nomedia")
}

pub(crate) fn is_audio_name(name: &str) -> bool {
    let name = name.trim_end_matches('.');
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return false;
    };
    if stem.is_empty() {
        return false;
    }
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "flac" | "mp3" | "m4a" | "mp4" | "m4b" | "opus" | "ogg" | "oga" | "wav" | "aiff" | "aif" | "aac"
    )
}

pub(crate) fn is_cover_name(name: &str) -> bool {
    let name = name.trim_end_matches('.');
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return false;
    };
    matches!(stem.to_ascii_lowercase().as_str(), "cover" | "folder" | "front")
        && matches!(
            extension.to_ascii_lowercase().as_str(),
            "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "avif"
        )
}

//! Turning a folder or archive into widget files, checked before anything runs.

use std::collections::BTreeSet;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Files;
use au_contracts::widget::WidgetKind;
use serde_json::Value;

use super::archive::{self, PathGuard, unpack_zip};
use super::rules::problems_error;
use super::{MAX_ARCHIVE_BYTES, MAX_ENTRIES, MAX_FILES, MAX_UNPACKED_BYTES, Staged, StagedFile};
use crate::manifest::Manifest;

pub(super) async fn read_folder(files: &dyn Files, root: &str) -> Result<Vec<StagedFile>, CoreError> {
    let root = root.trim_end_matches('/');
    if root.is_empty() {
        return Err(invalid("the widget folder is empty"));
    }
    let mut guard = PathGuard::new();
    let mut out = Vec::new();
    let mut total: u64 = 0;
    let mut seen = 0usize;
    let mut folders: Vec<(String, String)> = vec![(String::new(), root.to_string())];
    while let Some((relative_dir, full_dir)) = folders.pop() {
        let entries = files.list(&full_dir).await?;
        for entry in entries {
            seen += 1;
            if seen > MAX_ENTRIES {
                return Err(invalid("the widget folder has too many entries"));
            }
            let relative = if relative_dir.is_empty() {
                entry.name.clone()
            } else {
                format!("{relative_dir}/{}", entry.name)
            };
            let full = format!("{full_dir}/{}", entry.name);
            let path = archive::safe_path(&relative)?;
            if entry.folder {
                guard.add_dir(&path)?;
                folders.push((path, full));
            } else {
                guard.add_file(&path)?;
                if out.len() >= MAX_FILES {
                    return Err(invalid(format!("the widget has more than {MAX_FILES} files")));
                }
                let bytes = files.read(&full).await?;
                total = total.saturating_add(bytes.len() as u64);
                if total > MAX_UNPACKED_BYTES {
                    return Err(invalid("the widget is larger than 2 MB unpacked"));
                }
                out.push(StagedFile { path, bytes });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

pub(super) fn from_archive(bytes: &[u8]) -> Result<Staged, CoreError> {
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return Err(invalid("the archive is too large"));
    }
    let id = super::sha256_hex(bytes);
    let files = unpack_zip(bytes)?;
    let (manifest, raw, files) = validate(files)?;
    Ok(Staged {
        id,
        manifest,
        raw,
        files,
    })
}

pub(super) fn validate(mut files: Vec<StagedFile>) -> Result<(Manifest, Value, Vec<StagedFile>), CoreError> {
    files.sort_by(|a, b| a.path.cmp(&b.path));
    if files.len() > MAX_FILES {
        return Err(invalid(format!("the widget has more than {MAX_FILES} files")));
    }
    let Some(manifest_file) = files.iter().find(|file| file.path == "widget.json") else {
        return Err(invalid("the widget has no widget.json"));
    };
    let text = std::str::from_utf8(&manifest_file.bytes).map_err(|_| invalid("widget.json is not UTF-8"))?;
    let raw: Value =
        serde_json::from_str(text).map_err(|error| invalid(format!("widget.json is not JSON: {error}")))?;
    let manifest = Manifest::parse_value(&raw).map_err(problems_error)?;
    let script = matches!(manifest.kind, WidgetKind::Script);
    let main = manifest.main.as_deref();
    if script && main.is_none() {
        return Err(invalid("a script widget needs a main file"));
    }
    for file in &files {
        if file.path == "widget.json" {
            continue;
        }
        if script && main == Some(file.path.as_str()) {
            continue;
        }
        picture_or_unsupported(file)?;
    }
    if let Some(main) = main
        && script
        && !files.iter().any(|file| file.path == main)
    {
        return Err(invalid(format!("the widget's script {main} is missing")));
    }
    Ok((manifest, raw, files))
}

fn picture_or_unsupported(file: &StagedFile) -> Result<(), CoreError> {
    let name = file.path.rsplit('/').next().unwrap_or(&file.path);
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    match extension.as_deref() {
        Some("png") => {
            if file
                .bytes
                .starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a])
            {
                Ok(())
            } else {
                Err(invalid(format!("the picture {} is not a PNG", file.path)))
            }
        }
        Some("jpg" | "jpeg") => {
            if file.bytes.starts_with(&[0xff, 0xd8, 0xff]) {
                Ok(())
            } else {
                Err(invalid(format!("the picture {} is not a JPEG", file.path)))
            }
        }
        Some("webp") => {
            if file.bytes.len() >= 12 && &file.bytes[0..4] == b"RIFF" && &file.bytes[8..12] == b"WEBP" {
                Ok(())
            } else {
                Err(invalid(format!("the picture {} is not a WebP", file.path)))
            }
        }
        Some("gif" | "svg" | "bmp" | "ico" | "tif" | "tiff" | "avif") => {
            Err(invalid(format!("the picture {} must be PNG, JPEG or WebP", file.path)))
        }
        Some("js") => Err(invalid(format!("the widget has an extra script file {}", file.path))),
        _ => Err(invalid(format!("the widget has an unsupported file {}", file.path))),
    }
}

/// Hosts of pictures the manifest links to, for the review.
pub(super) fn art_hosts(raw: &Value) -> Vec<String> {
    let mut hosts = BTreeSet::new();
    collect_hosts(raw, &mut hosts);
    hosts.into_iter().collect()
}

fn collect_hosts(value: &Value, hosts: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            if let Some(art) = fields.get("art").and_then(Value::as_str) {
                add_host(art, hosts);
            }
            if fields.get("kind").and_then(Value::as_str) == Some("picture")
                && let Some(default) = fields.get("default").and_then(Value::as_str)
            {
                add_host(default, hosts);
            }
            for child in fields.values() {
                collect_hosts(child, hosts);
            }
        }
        Value::Array(list) => {
            for child in list {
                collect_hosts(child, hosts);
            }
        }
        _ => {}
    }
}

fn add_host(text: &str, hosts: &mut BTreeSet<String>) {
    if !text.starts_with("http://") && !text.starts_with("https://") {
        return;
    }
    let Ok(url) = url::Url::parse(text) else {
        return;
    };
    if let Some(host) = url.host_str() {
        hosts.insert(host.to_ascii_lowercase());
    }
}

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}

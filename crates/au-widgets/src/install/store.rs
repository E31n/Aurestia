//! The layout on disk of installed and own widgets.
//!
//! `<data>/widgets/<id>/<version>/` holds one reviewed version; `<id>/meta.json` says which version is active, who
//! wrote it and what the user allowed. Replacing a version writes a temporary folder first and swaps by rename, so a
//! crash leaves the old version or the new one, never half of either.

use std::sync::atomic::{AtomicU64, Ordering};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Size;
use au_contracts::ids::WidgetId;
use au_contracts::platform::{Dirs, Files};
use au_contracts::widget::{Permission, WidgetInfo, WidgetKind, WidgetOrigin, WidgetState};
use serde::{Deserialize, Serialize};

use super::{StagedFile, join_problems};
use crate::manifest::Manifest;

static NEXT: AtomicU64 = AtomicU64::new(1);

fn next_number() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Meta {
    pub origin: WidgetOrigin,
    pub author: String,
    pub active: String,
    pub grants: Vec<Permission>,
}

impl Meta {
    pub(super) fn new(origin: WidgetOrigin, author: String, active: String, grants: Vec<Permission>) -> Self {
        Self {
            origin,
            author,
            active,
            grants,
        }
    }
}

pub(super) struct Stored {
    pub id: String,
    pub meta: Meta,
    pub manifest: Option<Manifest>,
    pub reason: Option<String>,
}

impl Stored {
    pub(super) fn info(&self) -> WidgetInfo {
        match &self.manifest {
            Some(manifest) => manifest.info(self.meta.origin, self.meta.grants.clone()),
            None => WidgetInfo {
                id: WidgetId(self.id.clone()),
                name: String::new(),
                version: self.meta.active.clone(),
                author: self.meta.author.clone(),
                kind: WidgetKind::Blocks,
                origin: self.meta.origin,
                grants: self.meta.grants.clone(),
                min: Size::default(),
                default: Size::default(),
                max: Size::default(),
                settings: Vec::new(),
                emblem: None,
                state: WidgetState::Broken {
                    reason: self
                        .reason
                        .clone()
                        .unwrap_or_else(|| "the widget cannot be read".to_string()),
                },
            },
        }
    }
}

pub(super) fn widgets_root(data: &str) -> String {
    format!("{}/widgets", data.trim_end_matches('/'))
}

pub(super) fn widget_dir(data: &str, id: &str) -> String {
    format!("{}/{}", widgets_root(data), id)
}

/// Where a widget's own key-value data lives, next to its versions so that removing it deletes both.
pub fn storage_dir(dirs: &Dirs, id: &str) -> String {
    format!("{}/storage", widget_dir(dirs.data.trim_end_matches('/'), id))
}

fn meta_path(dir: &str) -> String {
    format!("{dir}/meta.json")
}

pub(super) async fn write_meta(files: &dyn Files, data: &str, id: &str, meta: &Meta) -> Result<(), CoreError> {
    let bytes = serde_json::to_vec(meta).map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))?;
    files.write(&meta_path(&widget_dir(data, id)), bytes).await
}

pub(super) async fn read(files: &dyn Files, data: &str, id: &str) -> Result<Option<Stored>, CoreError> {
    let dir = widget_dir(data, id);
    let meta_bytes = match files.read(&meta_path(&dir)).await {
        Ok(bytes) => bytes,
        Err(error) if error.code == ErrorCode::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let Ok(meta) = serde_json::from_slice::<Meta>(&meta_bytes) else {
        return Ok(None);
    };
    recover(files, &dir, &meta.active).await;
    let manifest_path = format!("{dir}/{}/widget.json", meta.active);
    let (manifest, reason) = match files.read(&manifest_path).await {
        Ok(bytes) => match std::str::from_utf8(&bytes) {
            Ok(text) => match Manifest::parse(text) {
                Ok(manifest) => (Some(manifest), None),
                Err(problems) => (None, Some(join_problems(&problems))),
            },
            Err(_) => (None, Some("the widget manifest is not UTF-8".to_string())),
        },
        Err(error) if error.code == ErrorCode::NotFound => (None, Some("the widget's manifest is missing".to_string())),
        Err(error) => return Err(error),
    };
    Ok(Some(Stored {
        id: id.to_string(),
        meta,
        manifest,
        reason,
    }))
}

/// A swap that stopped between moving the old version aside and moving the new one in leaves `.old-*`; put it back.
async fn recover(files: &dyn Files, dir: &str, active: &str) {
    let Ok(entries) = files.list(dir).await else {
        return;
    };
    if entries.iter().any(|entry| entry.folder && entry.name == active) {
        return;
    }
    let mut backups: Vec<String> = entries
        .into_iter()
        .filter(|entry| entry.folder && entry.name.starts_with(".old-"))
        .map(|entry| entry.name)
        .collect();
    backups.sort();
    if let Some(name) = backups.first() {
        let _ = files.rename(&format!("{dir}/{name}"), &format!("{dir}/{active}")).await;
    }
}

pub(super) async fn write_package(
    files: &dyn Files,
    data: &str,
    id: &str,
    version: &str,
    staged: &[StagedFile],
    meta: &Meta,
    old_version: Option<&str>,
) -> Result<(), CoreError> {
    let dir = widget_dir(data, id);
    let number = next_number();
    let temp = format!("{dir}/.tmp-{number}");
    let _ = files.remove(&temp).await;
    for file in staged {
        let path = format!("{temp}/{}", file.path);
        if let Err(error) = files.write(&path, file.bytes.clone()).await {
            let _ = files.remove(&temp).await;
            return Err(error);
        }
    }
    let target = format!("{dir}/{version}");
    let same = old_version.is_some_and(|old| old == version);
    let backup = format!("{dir}/.old-{number}");
    if same {
        let _ = files.remove(&backup).await;
        if let Err(error) = files.rename(&target, &backup).await {
            let _ = files.remove(&temp).await;
            return Err(error);
        }
    } else {
        let _ = files.remove(&target).await;
    }
    if let Err(error) = files.rename(&temp, &target).await {
        let _ = files.remove(&temp).await;
        if same {
            let _ = files.rename(&backup, &target).await;
        }
        return Err(error);
    }
    if let Err(error) = write_meta(files, data, id, meta).await {
        let _ = files.remove(&target).await;
        if same {
            let _ = files.rename(&backup, &target).await;
        }
        return Err(error);
    }
    if same {
        let _ = files.remove(&backup).await;
    } else if let Some(old) = old_version {
        let _ = files.remove(&format!("{dir}/{old}")).await;
    }
    Ok(())
}

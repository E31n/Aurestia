//! Where downloads live, which paths are ours, and publishing the list.

use std::sync::atomic::Ordering;

use au_contracts::engine::{DownloadItem, DownloadState};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{UnixMs, VersionId};
use au_contracts::model::Codec;
use au_contracts::platform::Files;

use crate::offline::{SharedPaths, cache_dir, downloads_prefix, hide_error, names};

use crate::offline::version::VersionInfo;

use super::Worker;

impl Worker {
    pub(super) async fn pick_final_path(
        &self,
        version: VersionId,
        info: &VersionInfo,
        codec: Codec,
        previous: &Option<String>,
    ) -> Result<String, CoreError> {
        let mut collide = 1u32;
        loop {
            let candidate = names::build_path(&self.shared.dirs.data, info, codec, collide);
            let lower = candidate.to_lowercase();
            let claimed = self.entries.iter().any(|(other, entry)| {
                *other != version && entry.path.as_deref().is_some_and(|path| path.to_lowercase() == lower)
            });
            let own_previous = previous.as_deref().is_some_and(|path| path.to_lowercase() == lower);
            let exists = if claimed {
                true
            } else {
                self.download_file_exists(&candidate).await?
            };
            if !claimed && (!exists || own_previous) {
                return Ok(candidate);
            }
            collide = collide.saturating_add(1);
            if collide > 9_999 {
                return Err(CoreError::new(
                    ErrorCode::Conflict,
                    "no free file name for the download",
                ));
            }
        }
    }

    async fn download_file_exists(&self, candidate: &str) -> Result<bool, CoreError> {
        let Some((folder, name)) = candidate.rsplit_once('/') else {
            return Ok(false);
        };
        match Files::list(self.files.as_ref(), folder).await {
            Ok(entries) => Ok(entries
                .iter()
                .any(|entry| !entry.folder && entry.name.eq_ignore_ascii_case(name))),
            Err(error) if error.code == ErrorCode::NotFound => Ok(false),
            Err(error) => Err(hide_error(error, "the downloads folder cannot be read")),
        }
    }

    pub(super) fn is_download_path(&self, path: &str) -> bool {
        managed_child(path, &downloads_prefix(&self.shared.dirs))
    }

    pub(super) fn is_managed_path(&self, path: &str) -> bool {
        if self.is_download_path(path) {
            return true;
        }
        managed_child(path, &format!("{}/", cache_dir(&self.shared.dirs)))
    }

    pub(super) fn is_cache_path(&self, version: VersionId, path: &str) -> bool {
        self.cache.get(&version).is_some_and(|cached| cached.path == path)
    }

    pub(super) fn update_cache_bytes(&self) {
        let bytes = self
            .cache
            .values()
            .fold(0u64, |sum, cached| sum.saturating_add(cached.bytes));
        self.shared.cache_bytes.store(bytes, Ordering::Relaxed);
    }

    pub(super) fn update_storage_full(&self) {
        let paused = self
            .entries
            .values()
            .filter(|entry| entry.state == DownloadState::Paused);
        let mut full = false;
        let mut any = false;
        for entry in paused {
            any = true;
            full |= entry
                .error
                .as_ref()
                .is_some_and(|error| matches!(&error.code, ErrorCode::StorageFull));
        }
        self.shared.storage_full.store(full, Ordering::Relaxed);
        self.shared.has_paused.store(any, Ordering::Relaxed);
    }

    pub(super) fn sync_shared_paths(&self) {
        let mut paths: std::sync::MutexGuard<'_, SharedPaths> = self.lock_paths();
        paths.local.clear();
        paths.cache.clear();
        for entry in self.entries.values() {
            if let Some(path) = &entry.path {
                paths.local.insert(entry.info.version, path.clone());
            }
        }
        for (version, cached) in &self.cache {
            paths.cache.insert(*version, cached.path.clone());
            paths.local.entry(*version).or_insert_with(|| cached.path.clone());
        }
    }

    pub(super) fn publish(&self) {
        let mut rows: Vec<(UnixMs, DownloadItem)> = self
            .entries
            .values()
            .map(|entry| (entry.created_at, entry.item()))
            .collect();
        rows.sort_by_key(|(created_at, item)| (*created_at, item.version.0));
        let items: Vec<DownloadItem> = rows.into_iter().map(|(_, item)| item).collect();
        {
            let current = self.items_tx.borrow();
            if current.as_slice() == items.as_slice() {
                return;
            }
        }
        let _ = self.items_tx.send_replace(items);
    }
}

fn managed_child(path: &str, prefix: &str) -> bool {
    let path = path.to_lowercase();
    let prefix = prefix.to_lowercase();
    path.strip_prefix(&prefix).is_some_and(|relative| {
        relative
            .split('/')
            .all(|part| !part.is_empty() && !part.ends_with(['.', ' ']) && !part.contains(['\\', ':']))
    })
}

#[cfg(test)]
mod tests {
    use super::managed_child;

    #[test]
    fn cleanup_only_accepts_children_of_the_managed_folder() {
        let root = "/data/downloads/";
        assert!(managed_child("/data/downloads/Artist/Album/Track.flac", root));
        for path in [
            "/data/downloads/../track",
            "/data/downloads/a/.. /track",
            "/data/downloads/a\\..\\track",
            "/data/downloads/C:/track",
            "/data/downloads//track",
        ] {
            assert!(!managed_child(path, root));
        }
    }
}

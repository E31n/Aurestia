//! Choosing downloads, resuming them and taking them out again.

use au_contracts::engine::{DownloadState, Quality};
use au_contracts::error::ErrorCode;
use au_contracts::ids::VersionId;
use au_contracts::platform::Dirs;

use crate::offline::{file_exists, file_len, hide_error, meta_path, part_name, part_path, parts_dir, remove_if_there};

use super::{Entry, Worker};

impl Worker {
    pub(super) async fn enqueue_one(&mut self, version: VersionId, quality: Quality) {
        let dirs = self.shared.dirs.clone();
        if let Some(state) = self.entries.get(&version).map(|entry| entry.state) {
            match state {
                DownloadState::Done => {
                    if self.entries.get(&version).is_some_and(|entry| entry.quality == quality) {
                        return;
                    }
                    if self.promote_cached(version, quality).await {
                        return;
                    }
                    self.discard_part(&dirs, version).await;
                    if let Some(entry) = self.entries.get_mut(&version) {
                        entry.state = DownloadState::Queued;
                        entry.quality = quality;
                        entry.bytes_done = 0;
                        entry.bytes_total = entry.info.size_bytes;
                        entry.error = None;
                        entry.generation = 0;
                    }
                    self.save_version(version).await;
                }
                DownloadState::Queued | DownloadState::Running => {
                    if self.entries.get(&version).is_some_and(|entry| entry.quality == quality) {
                        return;
                    }
                    drop(self.jobs.remove(&version));
                    self.discard_part(&dirs, version).await;
                    if let Some(entry) = self.entries.get_mut(&version) {
                        entry.state = DownloadState::Queued;
                        entry.quality = quality;
                        entry.bytes_done = 0;
                        entry.bytes_total = entry.info.size_bytes;
                        entry.error = None;
                        entry.generation = 0;
                    }
                    self.save_version(version).await;
                }
                DownloadState::Paused | DownloadState::Failed => {
                    if self.entries.get(&version).is_some_and(|entry| entry.quality == quality) {
                        let part = file_len(self.files.as_ref(), &parts_dir(&dirs), &part_name(version))
                            .await
                            .unwrap_or(0);
                        let meta_total = crate::offline::meta::load(self.files.as_ref(), &meta_path(&dirs, version))
                            .await
                            .and_then(|meta| meta.total);
                        if let Some(entry) = self.entries.get_mut(&version) {
                            entry.state = DownloadState::Queued;
                            entry.error = None;
                            entry.bytes_done = part;
                            entry.bytes_total = meta_total.or(entry.bytes_total);
                            entry.generation = 0;
                        }
                    } else {
                        self.discard_part(&dirs, version).await;
                        if let Some(entry) = self.entries.get_mut(&version) {
                            entry.state = DownloadState::Queued;
                            entry.quality = quality;
                            entry.bytes_done = 0;
                            entry.bytes_total = entry.info.size_bytes;
                            entry.error = None;
                            entry.generation = 0;
                        }
                    }
                    self.save_version(version).await;
                }
                _ => {}
            }
            return;
        }

        let info = match self.lookup(version).await {
            Ok(Some(info)) => info,
            Ok(None) => return,
            Err(error) => {
                tracing::debug!(code = ?error.code, "a download's version could not be read");
                return;
            }
        };
        if let Some(cached) = self.cache.get(&version).cloned() {
            if file_exists(self.files.as_ref(), &cached.path).await {
                self.cleanup_files(version).await;
                let entry = Entry {
                    info,
                    state: DownloadState::Done,
                    quality,
                    bytes_done: cached.bytes,
                    bytes_total: Some(cached.bytes),
                    error: None,
                    created_at: self.now(),
                    path: Some(cached.path),
                    generation: 0,
                };
                self.entries.insert(version, entry);
                self.save_version(version).await;
                return;
            }
            self.cache.remove(&version);
            self.update_cache_bytes();
            self.sync_shared_paths();
        }
        let part = file_len(self.files.as_ref(), &parts_dir(&dirs), &part_name(version))
            .await
            .unwrap_or(0);
        let meta = crate::offline::meta::load(self.files.as_ref(), &meta_path(&dirs, version)).await;
        let (bytes_done, bytes_total) = match meta {
            Some(meta) if part > 0 && meta.quality == quality && meta.format.is_some() => {
                (part, meta.total.or(info.size_bytes))
            }
            _ => {
                if part > 0 {
                    remove_if_there(self.files.as_ref(), &part_path(&dirs, version)).await;
                }
                remove_if_there(self.files.as_ref(), &meta_path(&dirs, version)).await;
                (0, info.size_bytes)
            }
        };
        let entry = Entry {
            info,
            state: DownloadState::Queued,
            quality,
            bytes_done,
            bytes_total,
            error: None,
            created_at: self.now(),
            path: None,
            generation: 0,
        };
        self.entries.insert(version, entry);
        self.save_version(version).await;
    }

    async fn promote_cached(&mut self, version: VersionId, quality: Quality) -> bool {
        let Some(cached) = self.cache.get(&version).cloned() else {
            return false;
        };
        if !file_exists(self.files.as_ref(), &cached.path).await {
            self.cache.remove(&version);
            self.update_cache_bytes();
            self.sync_shared_paths();
            return false;
        }
        let Some(entry) = self.entries.get_mut(&version) else {
            return false;
        };
        let old_path = entry.path.replace(cached.path.clone());
        let old_bytes = (entry.bytes_done, entry.bytes_total);
        entry.state = DownloadState::Done;
        entry.quality = quality;
        entry.bytes_done = cached.bytes;
        entry.bytes_total = Some(cached.bytes);
        entry.error = None;
        entry.generation = 0;
        if !self.save_version(version).await {
            if let Some(entry) = self.entries.get_mut(&version) {
                entry.path = old_path;
                (entry.bytes_done, entry.bytes_total) = old_bytes;
            }
            return true;
        }
        self.cleanup_files(version).await;
        if let Some(old) = old_path
            && old != cached.path
            && self.is_download_path(&old)
            && !self.is_cache_path(version, &old)
        {
            remove_if_there(self.files.as_ref(), &old).await;
        }
        true
    }

    pub(super) async fn save_version(&mut self, version: VersionId) -> bool {
        let Some(record) = self.entries.get(&version).map(Entry::record) else {
            return false;
        };
        match self.media.save_download(record).await {
            Ok(()) => true,
            Err(error) if error.code == ErrorCode::NotFound => {
                self.entries.remove(&version);
                self.cleanup_files(version).await;
                false
            }
            Err(error) => {
                tracing::debug!(code = ?error.code, "a download was not saved");
                if let Some(entry) = self.entries.get_mut(&version) {
                    entry.state = DownloadState::Failed;
                    entry.error = Some(hide_error(error, "the download could not be saved"));
                }
                false
            }
        }
    }

    async fn discard_part(&self, dirs: &Dirs, version: VersionId) {
        remove_if_there(self.files.as_ref(), &part_path(dirs, version)).await;
        remove_if_there(self.files.as_ref(), &meta_path(dirs, version)).await;
    }

    pub(super) async fn cleanup_files(&self, version: VersionId) {
        self.discard_part(&self.shared.dirs, version).await;
    }

    pub(super) async fn remove_one(&mut self, version: VersionId) {
        drop(self.jobs.remove(&version));
        let entry = self.entries.remove(&version);
        self.cleanup_files(version).await;
        let stored = match self.media.remove_download(version).await {
            Ok(path) => path,
            Err(error) => {
                tracing::debug!(code = ?error.code, "a download was not removed");
                None
            }
        };
        let mut paths = Vec::new();
        if let Some(path) = entry.and_then(|entry| entry.path) {
            paths.push(path);
        }
        if let Some(path) = stored
            && !paths.contains(&path)
        {
            paths.push(path);
        }
        for path in paths {
            if self.is_cache_path(version, &path) {
                continue;
            }
            if self.is_download_path(&path) {
                remove_if_there(self.files.as_ref(), &path).await;
            }
        }
        self.update_storage_full();
        self.sync_shared_paths();
        self.publish();
    }

    pub(super) async fn pause_all(&mut self) {
        self.shared.paused_all.store(true, std::sync::atomic::Ordering::Relaxed);
        let running: Vec<VersionId> = self.jobs.keys().copied().collect();
        for version in running {
            drop(self.jobs.remove(&version));
        }
        let paused: Vec<VersionId> = self
            .entries
            .values()
            .filter(|entry| matches!(entry.state, DownloadState::Queued | DownloadState::Running))
            .map(|entry| entry.info.version)
            .collect();
        for version in paused {
            let record = {
                let Some(entry) = self.entries.get_mut(&version) else {
                    continue;
                };
                entry.state = DownloadState::Paused;
                entry.error = None;
                entry.generation = 0;
                entry.record()
            };
            if let Err(error) = self.media.save_download(record).await {
                tracing::debug!(code = ?error.code, "a paused download was not saved");
            }
        }
        self.after_change().await;
    }

    pub(super) async fn resume_all(&mut self) {
        self.shared
            .paused_all
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let paused: Vec<VersionId> = self
            .entries
            .values()
            .filter(|entry| entry.state == DownloadState::Paused)
            .map(|entry| entry.info.version)
            .collect();
        for version in paused {
            let record = {
                let Some(entry) = self.entries.get_mut(&version) else {
                    continue;
                };
                entry.state = DownloadState::Queued;
                entry.error = None;
                entry.generation = 0;
                entry.record()
            };
            if let Err(error) = self.media.save_download(record).await {
                tracing::debug!(code = ?error.code, "a resumed download was not saved");
            }
        }
        self.after_change().await;
    }
}

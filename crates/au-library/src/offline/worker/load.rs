//! Reading back the plan and the playback cache from the last run.

use au_contracts::engine::DownloadState;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::VersionId;
use au_contracts::platform::{Dirs, Files};

use crate::offline::{CACHE_KIND, file_exists, file_len, meta_path, part_name, parts_dir, remove_if_there};

use super::{CachedFile, DownloadRecord, Entry, Worker, version};

impl Worker {
    pub(super) async fn load(&mut self) {
        let cache_entries = match self.media.cache_entries(CACHE_KIND).await {
            Ok(entries) => entries,
            Err(error) => {
                tracing::warn!(code = ?error.code, "cached files could not be read");
                Vec::new()
            }
        };
        // The database returns oldest first. Bound older installations before
        // the player has restored its queue, without touching pinned downloads.
        let mut recent = [None; 3];
        for entry in cache_entries {
            let Ok(id) = entry.key.parse::<i64>() else { continue };
            let version = VersionId(id);
            if file_exists(self.files.as_ref(), &entry.path).await {
                recent.rotate_left(1);
                recent[2] = Some(version);
                self.cache.insert(
                    version,
                    CachedFile {
                        path: entry.path,
                        bytes: entry.bytes,
                    },
                );
            }
        }
        self.update_cache_bytes();

        let mut complete = true;
        let records = match self.media.downloads().await {
            Ok(records) => records,
            Err(error) => {
                complete = false;
                tracing::warn!(code = ?error.code, "downloads could not be read");
                Vec::new()
            }
        };
        let mut records = records.into_iter();
        while !records.as_slice().is_empty() {
            let batch = records.by_ref().take(500).collect();
            complete &= self.restore_batch(batch).await;
        }
        // A missing row in an incomplete snapshot is not evidence of an abandoned download.
        if complete {
            self.cleanup_parts(&self.shared.dirs).await;
        }
        if self.cache.len() > recent.len() {
            self.prune_cache(recent).await;
        }
        self.update_storage_full();
        self.sync_shared_paths();
        self.publish();
        self.evict_cache().await;
        let _ = self.loaded_tx.send_replace(true);
        self.schedule().await;
    }

    async fn restore_batch(&mut self, records: Vec<DownloadRecord>) -> bool {
        let mut complete = true;
        let dirs = self.shared.dirs.clone();
        let ids: Vec<_> = records.iter().map(|record| record.version.0).collect();
        let mut versions = version::lookup_many(&self.db, &ids).await;
        for record in records {
            let version = record.version;
            let record_path = record.path.clone();
            // A single unreadable row must not prevent recovery of the other downloads.
            let found = match &mut versions {
                Ok(batch) => Ok(batch.remove(&version)),
                Err(_) => self.lookup(version).await,
            };
            let info = match found {
                Ok(Some(info)) => info,
                Ok(None) => {
                    let _ = self.media.remove_download(version).await;
                    if let Some(path) = record_path.as_deref()
                        && self.is_download_path(path)
                    {
                        remove_if_there(self.files.as_ref(), path).await;
                    }
                    continue;
                }
                Err(error) => {
                    complete = false;
                    tracing::warn!(code = ?error.code, "a download's version could not be read");
                    continue;
                }
            };
            let mut entry = Entry {
                info,
                state: record.state,
                quality: record.quality,
                bytes_done: record.bytes_done,
                bytes_total: record.bytes_total,
                error: record.error,
                created_at: record.created_at,
                path: record.path,
                generation: 0,
            };
            match entry.state {
                DownloadState::Done => {
                    let managed = entry.path.as_deref().is_some_and(|path| self.is_managed_path(path));
                    let exists = match &entry.path {
                        Some(path) if managed => file_exists(self.files.as_ref(), path).await,
                        Some(_) => true,
                        None => false,
                    };
                    if !exists {
                        entry.state = DownloadState::Failed;
                        entry.error = Some(CoreError::new(ErrorCode::NotFound, "the downloaded file is missing"));
                        entry.path = None;
                        entry.bytes_done = 0;
                        self.persist(&entry).await;
                    }
                }
                DownloadState::Queued | DownloadState::Running => {
                    entry.state = DownloadState::Queued;
                    entry.error = None;
                    let path = entry.path.clone();
                    let missing = match path.as_deref() {
                        Some(path) if self.is_managed_path(path) => !file_exists(self.files.as_ref(), path).await,
                        _ => false,
                    };
                    if missing {
                        entry.path = None;
                    }
                    let part = file_len(self.files.as_ref(), &parts_dir(&dirs), &part_name(version))
                        .await
                        .unwrap_or(0);
                    entry.bytes_done = part;
                    if part > 0
                        && let Some(meta) =
                            crate::offline::meta::load(self.files.as_ref(), &meta_path(&dirs, version)).await
                    {
                        entry.bytes_total = meta.total.or(entry.bytes_total);
                    }
                    self.persist(&entry).await;
                }
                DownloadState::Paused | DownloadState::Failed => {
                    let path = entry.path.clone();
                    let missing = match path.as_deref() {
                        Some(path) if self.is_managed_path(path) => !file_exists(self.files.as_ref(), path).await,
                        _ => false,
                    };
                    if missing {
                        entry.path = None;
                    }
                    entry.bytes_done = file_len(self.files.as_ref(), &parts_dir(&dirs), &part_name(version))
                        .await
                        .unwrap_or(0);
                }
                _ => {}
            }
            self.entries.insert(version, entry);
        }
        complete
    }

    async fn persist(&self, entry: &Entry) {
        if let Err(error) = self.media.save_download(entry.record()).await {
            tracing::debug!(code = ?error.code, "a download was not saved while loading");
        }
    }

    async fn cleanup_parts(&self, dirs: &Dirs) {
        let folder = parts_dir(dirs);
        let Ok(entries) = Files::list(self.files.as_ref(), &folder).await else {
            return;
        };
        for entry in entries {
            if entry.folder {
                continue;
            }
            let Some(stem) = entry.name.split('.').next() else {
                continue;
            };
            let Ok(id) = stem.parse::<i64>() else { continue };
            if !self.entries.contains_key(&VersionId(id)) {
                remove_if_there(self.files.as_ref(), &format!("{folder}/{}", entry.name)).await;
            }
        }
    }
}

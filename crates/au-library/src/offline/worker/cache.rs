//! The playback cache: copies, uses and least-recently-used eviction.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use au_contracts::engine::{DownloadState, PlayStatus, PlaybackSlice};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::VersionId;
use au_contracts::rt::Runtime;
use tokio::sync::watch;

use crate::offline::cache as cache_copy;
use crate::offline::names;
use crate::offline::{CACHE_KIND, cache_key, cache_path, cache_temp_path, file_exists, hide_error, remove_if_there};

use super::{CachedFile, JobSlot, Worker};

impl Worker {
    pub(super) async fn offer_cache(&mut self, version: VersionId, file: String) {
        if self
            .entries
            .get(&version)
            .is_some_and(|entry| entry.state == DownloadState::Done)
        {
            return;
        }
        let info = match self.lookup(version).await {
            Ok(Some(info)) => info,
            Ok(None) => return,
            Err(error) => {
                tracing::debug!(code = ?error.code, "a played stream's version could not be read");
                return;
            }
        };
        let dirs = self.shared.dirs.clone();
        let ext = names::extension(info.codec);
        let target = cache_path(&dirs, version, ext);
        let temp = cache_temp_path(&dirs, version, ext);
        let generation = self.take_generation();
        drop(self.cache_jobs.remove(&version));
        let task = cache_copy::copy(
            self.files.clone(),
            file,
            temp,
            target,
            version,
            generation,
            self.events.clone(),
        );
        let handle = Runtime::spawn(self.rt.as_ref(), "offline-cache", task);
        self.cache_jobs.insert(
            version,
            JobSlot {
                _handle: handle,
                generation,
            },
        );
    }

    pub(super) async fn touch_cache(&mut self, version: VersionId) {
        let Some(cached) = self.cache.get(&version).cloned() else {
            return;
        };
        let key = cache_key(version);
        let now = self.now();
        if let Err(error) = self
            .media
            .cache_touch(CACHE_KIND, &key, &cached.path, cached.bytes, now)
            .await
        {
            tracing::debug!(code = ?error.code, "a cache use was not saved");
        }
    }

    pub(super) async fn cache_done(&mut self, version: VersionId, generation: u64, path: String, bytes: u64) {
        if !self.is_cache_current(version, generation) {
            return;
        }
        drop(self.cache_jobs.remove(&version));
        let done_path = self
            .entries
            .get(&version)
            .filter(|entry| entry.state == DownloadState::Done)
            .and_then(|entry| entry.path.clone());
        if done_path.as_deref() == Some(path.as_str()) {
            return;
        }
        if done_path.is_some() || !file_exists(self.files.as_ref(), &path).await {
            remove_if_there(self.files.as_ref(), &path).await;
            return;
        }
        let key = cache_key(version);
        let now = self.now();
        if let Err(error) = self.media.cache_touch(CACHE_KIND, &key, &path, bytes, now).await {
            tracing::debug!(code = ?error.code, "a cached file was not recorded");
            remove_if_there(self.files.as_ref(), &path).await;
            return;
        }
        self.cache.insert(version, CachedFile { path, bytes });
        self.update_cache_bytes();
        self.sync_shared_paths();
        self.evict_cache().await;
    }

    pub(super) async fn clear_cache(
        &mut self,
        playback: &watch::Receiver<Arc<PlaybackSlice>>,
    ) -> Result<bool, CoreError> {
        let active = || {
            let now = playback.borrow();
            match now.status {
                PlayStatus::Idle | PlayStatus::Failed => None,
                _ => now.version,
            }
        };
        let current = active();
        let mut candidates = Vec::new();
        for (&version, cached) in &self.cache {
            // A pinned copy may be the only download, even if saving its new state failed.
            if Some(version) == current || self.entries.contains_key(&version) || self.cache_jobs.contains_key(&version)
            {
                continue;
            }
            // A database path alone is not proof that we own the file.
            let Some((_, ext)) = cached.path.rsplit_once('.') else {
                continue;
            };
            if !ext.is_empty()
                && ext.bytes().all(|byte| byte.is_ascii_alphanumeric())
                && cached.path == cache_path(&self.shared.dirs, version, ext)
            {
                candidates.push((cache_key(version), cached.path.clone()));
            }
        }
        if candidates.is_empty() {
            return Ok(false);
        }
        let taken = self.media.cache_take_unpinned(CACHE_KIND, candidates).await?;
        let mut cleared = false;
        let mut failure = None;
        for (key, path) in taken {
            let Ok(id) = key.parse::<i64>() else { continue };
            let version = VersionId(id);
            // Stop handing out the path before unlinking it. Playback may have advanced during the transaction.
            self.lock_paths().local.remove(&version);
            if Some(version) == active() {
                self.touch_cache(version).await;
                continue;
            }
            if let Err(error) = self.files.remove(&path).await
                && error.code != ErrorCode::NotFound
            {
                // Keep failed removals discoverable and retryable.
                self.touch_cache(version).await;
                failure = Some(hide_error(error, "a playback cache file could not be removed"));
                continue;
            }
            self.cache.remove(&version);
            cleared = true;
        }
        self.update_cache_bytes();
        self.sync_shared_paths();
        failure.map_or(Ok(cleared), Err)
    }

    pub(super) async fn evict_cache(&mut self) {
        let limit = self.shared.cache_limit.load(Ordering::Relaxed);
        let evicted = match self.media.cache_evict(CACHE_KIND, limit).await {
            Ok(evicted) => evicted,
            Err(error) => {
                tracing::warn!(code = ?error.code, "cached files could not be evicted");
                return;
            }
        };
        if evicted.is_empty() {
            return;
        }
        for entry in evicted {
            if let Ok(id) = entry.key.parse::<i64>() {
                let version = VersionId(id);
                if self.cache.get(&version).is_some_and(|cached| cached.path == entry.path) {
                    self.cache.remove(&version);
                }
            }
            remove_if_there(self.files.as_ref(), &entry.path).await;
        }
        self.update_cache_bytes();
        self.sync_shared_paths();
    }
}

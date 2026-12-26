//! Finished downloads, failed or paused ones, and the event loop's changes.

use au_contracts::engine::{DownloadState, Quality};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{UnixMs, VersionId};
use au_contracts::model::{AudioFormat, Codec};
use au_contracts::platform::Files;
use au_store::media::DownloadRecord;

use crate::offline::version::VersionInfo;
use crate::offline::{TagHook, file_len, hide_error, meta_path, part_name, part_path, parts_dir, remove_if_there};

use super::{Event, Outcome, Worker};

struct DoneParts {
    info: VersionInfo,
    quality: Quality,
    created_at: UnixMs,
    previous: Option<String>,
    bytes: u64,
    format: AudioFormat,
}

impl Worker {
    pub(super) async fn handle_event(&mut self, event: Event) {
        match event {
            Event::Progress {
                version,
                generation,
                bytes_done,
                bytes_total,
            } => {
                if !self.is_current(version, generation) {
                    return;
                }
                let record = {
                    let Some(entry) = self.entries.get_mut(&version) else {
                        return;
                    };
                    if entry.state != DownloadState::Running {
                        return;
                    }
                    entry.bytes_done = bytes_done;
                    if bytes_total.is_some() {
                        entry.bytes_total = bytes_total;
                    }
                    entry.record()
                };
                if let Err(error) = self.media.save_download(record).await {
                    if error.code == ErrorCode::NotFound {
                        self.abandon(version).await;
                        self.after_change().await;
                        return;
                    }
                    tracing::debug!(code = ?error.code, "a download progress was not saved");
                }
                self.publish();
            }
            Event::CacheDone {
                version,
                generation,
                path,
                bytes,
            } => self.cache_done(version, generation, path, bytes).await,
            Event::CacheFailed {
                version,
                generation,
                code,
            } => {
                if !self.is_cache_current(version, generation) {
                    return;
                }
                drop(self.cache_jobs.remove(&version));
                tracing::debug!(?code, "a played stream was not cached");
            }
            Event::Finished {
                version,
                generation,
                outcome,
            } => {
                if !self.is_current(version, generation) {
                    return;
                }
                drop(self.jobs.remove(&version));
                self.finish(version, outcome).await;
                self.evict_cache().await;
                self.after_change().await;
            }
        }
    }

    async fn finish(&mut self, version: VersionId, outcome: Outcome) {
        let Some((info, quality, created_at, previous)) = self
            .entries
            .get(&version)
            .map(|entry| (entry.info.clone(), entry.quality, entry.created_at, entry.path.clone()))
        else {
            self.cleanup_files(version).await;
            return;
        };
        match outcome {
            Outcome::Done { bytes, format } => {
                let parts = DoneParts {
                    info,
                    quality,
                    created_at,
                    previous,
                    bytes,
                    format,
                };
                self.finish_done(version, parts).await;
            }
            Outcome::Local { path } => {
                self.finish_local(version, quality, created_at, previous, path).await;
            }
            Outcome::Paused {
                error,
                bytes_done,
                bytes_total,
            } => {
                let actual = file_len(self.files.as_ref(), &parts_dir(&self.shared.dirs), &part_name(version))
                    .await
                    .unwrap_or(bytes_done);
                self.set_state(version, DownloadState::Paused, Some(error), actual, bytes_total)
                    .await;
            }
            Outcome::Failed {
                error,
                bytes_done,
                bytes_total,
            } => {
                let actual = file_len(self.files.as_ref(), &parts_dir(&self.shared.dirs), &part_name(version))
                    .await
                    .unwrap_or(bytes_done);
                self.set_state(version, DownloadState::Failed, Some(error), actual, bytes_total)
                    .await;
            }
        }
    }

    async fn finish_done(&mut self, version: VersionId, parts: DoneParts) {
        let DoneParts {
            info,
            quality,
            created_at,
            previous,
            bytes,
            format,
        } = parts;
        let dirs = self.shared.dirs.clone();
        let part_len = file_len(self.files.as_ref(), &parts_dir(&dirs), &part_name(version))
            .await
            .unwrap_or(0);
        if part_len != bytes {
            self.set_state(
                version,
                DownloadState::Failed,
                Some(CoreError::new(ErrorCode::Corrupt, "the downloaded file is incomplete")),
                part_len,
                Some(bytes),
            )
            .await;
            return;
        }
        let codec = if format.codec == Codec::Other {
            info.codec
        } else {
            format.codec
        };
        let final_path = match self.pick_final_path(&info, codec).await {
            Ok(path) => path,
            Err(error) => {
                self.set_state(version, DownloadState::Failed, Some(error), bytes, Some(bytes))
                    .await;
                return;
            }
        };
        let source = part_path(&dirs, version);
        if let Err(error) = Files::rename(self.files.as_ref(), &source, &final_path).await {
            if error.code == ErrorCode::StorageFull {
                self.set_state(
                    version,
                    DownloadState::Paused,
                    Some(CoreError::new(ErrorCode::StorageFull, "the disk is full")),
                    bytes,
                    Some(bytes),
                )
                .await;
            } else {
                self.set_state(
                    version,
                    DownloadState::Failed,
                    Some(hide_error(error, "the download could not be saved")),
                    bytes,
                    Some(bytes),
                )
                .await;
            }
            return;
        }
        remove_if_there(self.files.as_ref(), &meta_path(&dirs, version)).await;
        let hook = self.tags.clone();
        if let Some(tags) = hook
            && let Err(error) = TagHook::written(tags.as_ref(), version, &final_path).await
        {
            tracing::warn!(code = ?error.code, "the finished download could not be tagged");
        }
        let record = DownloadRecord {
            version,
            state: DownloadState::Done,
            quality,
            path: Some(final_path.clone()),
            bytes_done: bytes,
            bytes_total: Some(bytes),
            error: None,
            created_at,
        };
        match self.media.save_download(record).await {
            Ok(()) => {
                if let Some(old) = previous.as_deref()
                    && old != final_path.as_str()
                    && self.is_download_path(old)
                    && !self.is_cache_path(version, old)
                {
                    remove_if_there(self.files.as_ref(), old).await;
                }
                if let Some(entry) = self.entries.get_mut(&version) {
                    entry.state = DownloadState::Done;
                    entry.path = Some(final_path);
                    entry.bytes_done = bytes;
                    entry.bytes_total = Some(bytes);
                    entry.error = None;
                    entry.generation = 0;
                }
                self.update_storage_full();
                self.sync_shared_paths();
                self.publish();
            }
            Err(error) if error.code == ErrorCode::NotFound => {
                remove_if_there(self.files.as_ref(), &final_path).await;
                self.entries.remove(&version);
                self.update_storage_full();
                self.sync_shared_paths();
                self.publish();
            }
            Err(error) => {
                remove_if_there(self.files.as_ref(), &final_path).await;
                self.set_state(
                    version,
                    DownloadState::Failed,
                    Some(hide_error(error, "the download could not be saved")),
                    0,
                    Some(bytes),
                )
                .await;
            }
        }
    }

    async fn finish_local(
        &mut self,
        version: VersionId,
        quality: Quality,
        created_at: UnixMs,
        previous: Option<String>,
        path: String,
    ) {
        let record = DownloadRecord {
            version,
            state: DownloadState::Done,
            quality,
            path: Some(path.clone()),
            bytes_done: 0,
            bytes_total: None,
            error: None,
            created_at,
        };
        match self.media.save_download(record).await {
            Ok(()) => {
                if let Some(old) = previous.as_deref()
                    && old != path.as_str()
                    && self.is_download_path(old)
                    && !self.is_cache_path(version, old)
                {
                    remove_if_there(self.files.as_ref(), old).await;
                }
                self.cleanup_files(version).await;
                if let Some(entry) = self.entries.get_mut(&version) {
                    entry.state = DownloadState::Done;
                    entry.path = Some(path);
                    entry.bytes_done = 0;
                    entry.bytes_total = None;
                    entry.error = None;
                    entry.generation = 0;
                }
                self.update_storage_full();
                self.sync_shared_paths();
                self.publish();
            }
            Err(error) if error.code == ErrorCode::NotFound => {
                self.entries.remove(&version);
                self.update_storage_full();
                self.sync_shared_paths();
                self.publish();
            }
            Err(error) => {
                self.set_state(
                    version,
                    DownloadState::Failed,
                    Some(hide_error(error, "the download could not be saved")),
                    0,
                    None,
                )
                .await;
            }
        }
    }

    pub(super) async fn set_state(
        &mut self,
        version: VersionId,
        state: DownloadState,
        error: Option<CoreError>,
        bytes_done: u64,
        bytes_total: Option<u64>,
    ) {
        let record = {
            let Some(entry) = self.entries.get_mut(&version) else {
                return;
            };
            entry.state = state;
            entry.error = error;
            entry.bytes_done = bytes_done;
            if bytes_total.is_some() || entry.bytes_total.is_none() {
                entry.bytes_total = bytes_total;
            }
            entry.generation = 0;
            entry.record()
        };
        if let Err(save_error) = self.media.save_download(record).await {
            if save_error.code == ErrorCode::NotFound {
                self.entries.remove(&version);
                self.cleanup_files(version).await;
            } else {
                tracing::debug!(code = ?save_error.code, "a download state was not saved");
            }
        }
        self.update_storage_full();
        self.sync_shared_paths();
        self.publish();
    }

    async fn abandon(&mut self, version: VersionId) {
        drop(self.jobs.remove(&version));
        if let Some(entry) = self.entries.remove(&version)
            && let Some(path) = entry.path
            && self.is_download_path(&path)
        {
            remove_if_there(self.files.as_ref(), &path).await;
        }
        let _ = self.media.remove_download(version).await;
        self.cleanup_files(version).await;
        self.update_storage_full();
        self.sync_shared_paths();
        self.publish();
    }
}

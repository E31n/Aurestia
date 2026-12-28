//! The one task that owns the download plan and the playback cache.

mod cache;
mod finish;
mod load;
mod paths;
mod queue;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use au_contracts::engine::{DownloadItem, DownloadState, PlaybackSlice, Quality};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{UnixMs, VersionId};
use au_contracts::model::AudioFormat;
use au_contracts::platform::{Dirs, Files, Network};
use au_contracts::provider::Providers;
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_net::http::Net;
use au_store::db::Db;
use au_store::media::{DownloadRecord, MediaRepo};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::sync::{oneshot, watch};

use super::job::{self, JobSpec};
use super::version::{self, VersionInfo};
use super::{Limits, Shared, TagHook, hide_error, lock, meta_path, part_name, part_path, parts_dir};

const MAX_ACTIVE: usize = 3;

/// Everything the offline worker works with. `dirs` names the app's data and cache folders; `limits` starts the
/// playback cache limit, the free space kept, whether a metered network is used and how free space is measured.
pub struct OfflineConfig {
    pub db: Db,
    pub rt: Arc<dyn Runtime>,
    pub net: Arc<Net>,
    pub files: Arc<dyn Files>,
    pub providers: Arc<dyn Providers>,
    pub network: watch::Receiver<Network>,
    pub dirs: Dirs,
    pub limits: Limits,
    /// SRC-04 writes tags, cover and lyrics through this after a download is renamed and before it is recorded.
    pub tags: Option<Arc<dyn TagHook>>,
}

pub(crate) enum Command {
    Enqueue {
        versions: Vec<VersionId>,
        quality: Quality,
    },
    Remove {
        versions: Vec<VersionId>,
    },
    OfferCache {
        version: VersionId,
        file: String,
    },
    TouchCache {
        version: VersionId,
    },
    PauseAll,
    ResumeAll,
    CacheLimitChanged,
    RetainCache([Option<VersionId>; 3]),
    ClearCache {
        playback: watch::Receiver<Arc<PlaybackSlice>>,
        reply: oneshot::Sender<Result<bool, CoreError>>,
    },
    NetworkChanged,
}

pub(crate) enum Outcome {
    Done {
        bytes: u64,
        format: AudioFormat,
    },
    Local {
        path: String,
    },
    Paused {
        error: CoreError,
        bytes_done: u64,
        bytes_total: Option<u64>,
    },
    Failed {
        error: CoreError,
        bytes_done: u64,
        bytes_total: Option<u64>,
    },
}

pub(crate) enum Event {
    Progress {
        version: VersionId,
        generation: u64,
        bytes_done: u64,
        bytes_total: Option<u64>,
    },
    CacheDone {
        version: VersionId,
        generation: u64,
        path: String,
        bytes: u64,
    },
    CacheFailed {
        version: VersionId,
        generation: u64,
        code: ErrorCode,
    },
    Finished {
        version: VersionId,
        generation: u64,
        outcome: Outcome,
    },
}

pub(super) struct Entry {
    pub(super) info: VersionInfo,
    pub(super) state: DownloadState,
    pub(super) quality: Quality,
    pub(super) bytes_done: u64,
    pub(super) bytes_total: Option<u64>,
    pub(super) error: Option<CoreError>,
    pub(super) created_at: UnixMs,
    pub(super) path: Option<String>,
    pub(super) generation: u64,
}

impl Entry {
    pub(super) fn record(&self) -> DownloadRecord {
        DownloadRecord {
            version: self.info.version,
            state: self.state,
            quality: self.quality,
            path: self.path.clone(),
            bytes_done: self.bytes_done,
            bytes_total: self.bytes_total,
            error: self.error.clone(),
            created_at: self.created_at,
        }
    }

    pub(super) fn item(&self) -> DownloadItem {
        DownloadItem {
            track: self.info.track,
            version: self.info.version,
            title: self.info.title.clone(),
            state: self.state,
            bytes_done: self.bytes_done,
            bytes_total: self.bytes_total,
            error: self.error.clone(),
        }
    }
}

pub(super) struct JobSlot {
    pub(super) _handle: TaskHandle,
    pub(super) generation: u64,
}

#[derive(Clone)]
pub(super) struct CachedFile {
    pub(super) path: String,
    pub(super) bytes: u64,
}

pub(super) struct Worker {
    pub(super) db: Db,
    pub(super) rt: Arc<dyn Runtime>,
    pub(super) net: Arc<Net>,
    pub(super) files: Arc<dyn Files>,
    pub(super) providers: Arc<dyn Providers>,
    pub(super) shared: Arc<Shared>,
    pub(super) media: MediaRepo,
    pub(super) events: UnboundedSender<Event>,
    pub(super) items_tx: watch::Sender<Vec<DownloadItem>>,
    pub(super) loaded_tx: watch::Sender<bool>,
    pub(super) network: watch::Receiver<Network>,
    pub(super) tags: Option<Arc<dyn TagHook>>,
    pub(super) entries: BTreeMap<VersionId, Entry>,
    pub(super) jobs: BTreeMap<VersionId, JobSlot>,
    pub(super) cache: BTreeMap<VersionId, CachedFile>,
    pub(super) window: Option<[Option<VersionId>; 3]>,
    pub(super) cache_jobs: BTreeMap<VersionId, JobSlot>,
    pub(super) next_generation: u64,
}

pub(crate) fn run(
    config: OfflineConfig,
    mut commands: UnboundedReceiver<Command>,
    items_tx: watch::Sender<Vec<DownloadItem>>,
    loaded_tx: watch::Sender<bool>,
    shared: Arc<Shared>,
) -> BoxFut<'static, ()> {
    Box::pin(async move {
        let OfflineConfig {
            db,
            rt,
            net,
            files,
            providers,
            network,
            tags,
            ..
        } = config;
        let (events, mut events_rx) = mpsc::unbounded_channel();
        let mut worker = Worker {
            media: MediaRepo::new(db.clone()),
            db,
            rt,
            net,
            files,
            providers,
            shared,
            events,
            items_tx,
            loaded_tx,
            network,
            tags,
            entries: BTreeMap::new(),
            jobs: BTreeMap::new(),
            cache: BTreeMap::new(),
            window: None,
            cache_jobs: BTreeMap::new(),
            next_generation: 1,
        };
        worker.load().await;
        let mut network = worker.network.clone();
        let mut network_alive = true;
        loop {
            tokio::select! {
                biased;
                command = commands.recv() => {
                    let Some(command) = command else { break; };
                    worker.handle_command(command).await;
                }
                event = events_rx.recv() => {
                    if let Some(event) = event {
                        worker.handle_event(event).await;
                    }
                }
                result = network.changed(), if network_alive => {
                    if result.is_err() {
                        network_alive = false;
                    }
                    worker.schedule().await;
                }
            }
        }
    })
}

impl Worker {
    async fn handle_command(&mut self, command: Command) {
        match command {
            Command::Enqueue { versions, quality } => {
                for version in versions {
                    self.enqueue_one(version, quality).await;
                }
                self.after_change().await;
            }
            Command::Remove { versions } => {
                for version in versions {
                    self.remove_one(version).await;
                }
                self.evict_cache().await;
                self.after_change().await;
            }
            Command::OfferCache { version, file } => self.offer_cache(version, file).await,
            Command::TouchCache { version } => self.touch_cache(version).await,
            Command::PauseAll => self.pause_all().await,
            Command::ResumeAll => self.resume_all().await,
            Command::RetainCache(versions) => {
                self.window = Some(versions);
                self.prune_cache(versions).await;
            }
            Command::CacheLimitChanged => self.evict_cache().await,
            Command::ClearCache { playback, reply } => {
                let _ = reply.send(self.clear_cache(&playback).await);
            }
            Command::NetworkChanged => self.schedule().await,
        }
    }

    async fn after_change(&mut self) {
        self.update_storage_full();
        self.sync_shared_paths();
        self.publish();
        self.schedule().await;
    }

    pub(super) fn network_allows(&self) -> bool {
        match *self.network.borrow() {
            Network::Unmetered => true,
            Network::Metered => self.shared.allow_metered.load(Ordering::Relaxed),
            Network::Offline => false,
            _ => true,
        }
    }

    pub(super) async fn schedule(&mut self) {
        if !self.network_allows() {
            self.suspend_running().await;
            return;
        }
        if self.shared.paused_all.load(Ordering::Relaxed) {
            return;
        }
        loop {
            if self.jobs.len() >= MAX_ACTIVE {
                return;
            }
            let next = self
                .entries
                .values()
                .filter(|entry| entry.state == DownloadState::Queued && !self.jobs.contains_key(&entry.info.version))
                .min_by_key(|entry| (entry.created_at, entry.info.version.0))
                .map(|entry| entry.info.version);
            let Some(version) = next else { return };
            self.start_job(version).await;
        }
    }

    async fn start_job(&mut self, version: VersionId) {
        let generation = self.take_generation();
        let dirs = self.shared.dirs.clone();
        let (spec, record) = {
            let Some(entry) = self.entries.get_mut(&version) else {
                return;
            };
            entry.generation = generation;
            entry.state = DownloadState::Running;
            entry.error = None;
            (
                JobSpec {
                    version,
                    source: entry.info.source,
                    item: entry.info.item.clone(),
                    quality: entry.quality,
                    parts_dir: parts_dir(&dirs),
                    part_name: part_name(version),
                    part_path: part_path(&dirs, version),
                    meta_path: meta_path(&dirs, version),
                    reserve_bytes: self.shared.reserve_bytes,
                    free_bytes: self.shared.free_bytes.clone(),
                },
                entry.record(),
            )
        };
        match self.media.save_download(record).await {
            Ok(()) => {}
            Err(error) if error.code == ErrorCode::NotFound => {
                self.entries.remove(&version);
                self.cleanup_files(version).await;
                self.update_storage_full();
                self.sync_shared_paths();
                self.publish();
                return;
            }
            Err(error) => {
                tracing::debug!(code = ?error.code, "a download start was not saved");
                if let Some(entry) = self.entries.get_mut(&version) {
                    entry.state = DownloadState::Failed;
                    entry.error = Some(hide_error(error, "the download could not be started"));
                    entry.generation = 0;
                }
                self.update_storage_full();
                self.publish();
                return;
            }
        }
        let task = job::run(
            self.rt.clone(),
            self.net.clone(),
            self.files.clone(),
            self.providers.clone(),
            spec,
            self.events.clone(),
            generation,
        );
        let handle = self.rt.spawn("offline-download", task);
        self.jobs.insert(
            version,
            JobSlot {
                _handle: handle,
                generation,
            },
        );
        self.publish();
    }

    async fn suspend_running(&mut self) {
        let running: Vec<VersionId> = self.jobs.keys().copied().collect();
        if running.is_empty() {
            return;
        }
        for version in &running {
            drop(self.jobs.remove(version));
        }
        for version in running {
            let record = {
                let Some(entry) = self.entries.get_mut(&version) else {
                    continue;
                };
                if entry.state != DownloadState::Running {
                    continue;
                }
                entry.state = DownloadState::Queued;
                entry.error = None;
                entry.generation = 0;
                entry.record()
            };
            if let Err(error) = self.media.save_download(record).await {
                tracing::debug!(code = ?error.code, "a suspended download was not saved");
            }
        }
        self.update_storage_full();
        self.publish();
    }

    pub(super) fn take_generation(&mut self) -> u64 {
        let generation = self.next_generation;
        self.next_generation = self.next_generation.wrapping_add(1);
        if self.next_generation == 0 {
            self.next_generation = 1;
        }
        generation
    }

    pub(super) fn is_current(&self, version: VersionId, generation: u64) -> bool {
        self.jobs
            .get(&version)
            .is_some_and(|slot| slot.generation == generation)
            && self
                .entries
                .get(&version)
                .is_some_and(|entry| entry.generation == generation)
    }

    pub(super) fn is_cache_current(&self, version: VersionId, generation: u64) -> bool {
        self.cache_jobs
            .get(&version)
            .is_some_and(|slot| slot.generation == generation)
    }

    pub(super) fn now(&self) -> UnixMs {
        self.rt.unix_ms()
    }

    pub(super) fn lock_paths(&self) -> std::sync::MutexGuard<'_, super::SharedPaths> {
        lock(&self.shared.paths)
    }

    pub(super) fn lookup(&self, version: VersionId) -> BoxFut<'static, Result<Option<VersionInfo>, CoreError>> {
        version::lookup(&self.db, version)
    }
}

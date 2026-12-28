//! Downloads and the playback cache.
//!
//! One worker task owns the plan. Calls into [`Offline`] return at once, and dropping the last handle stops the worker
//! and every download in flight.

mod cache;
mod job;
mod meta;
mod names;
mod version;
mod worker;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::engine::{DownloadItem, PlaybackSlice, Quality};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::VersionId;
use au_contracts::platform::{Dirs, Files};
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync, Runtime, TaskHandle};
use tokio::sync::{mpsc, oneshot, watch};

pub use self::worker::OfflineConfig;

/// The kind of cache entries the playback cache keeps in `cache_entries`.
pub const CACHE_KIND: &str = "playback";

/// Free space on the volume that holds the app's files, when the platform knows it.
#[cfg(not(target_family = "wasm"))]
pub type FreeBytes = Arc<dyn Fn() -> Option<u64> + Send + Sync>;
#[cfg(target_family = "wasm")]
pub type FreeBytes = Arc<dyn Fn() -> Option<u64>>;

/// Space the playback cache may take, the free space kept beside downloads, and whether a metered network is used.
#[derive(Clone)]
pub struct Limits {
    /// Most bytes the playback cache may take.
    pub cache_bytes: u64,
    /// Free space kept on the volume after downloads and the cache.
    pub reserve_bytes: u64,
    /// Download while the network is metered.
    pub metered_downloads: bool,
    /// Reports free bytes on the volume, if the platform can.
    pub free_bytes: Option<FreeBytes>,
}

impl Limits {
    /// 1 GiB stays free on the volume.
    pub const RESERVE_BYTES: u64 = 1 << 30;
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            cache_bytes: 2 * (1 << 30),
            reserve_bytes: Self::RESERVE_BYTES,
            metered_downloads: false,
            free_bytes: None,
        }
    }
}

/// Runs on a finished download after its file is complete and renamed, before the database records it. SRC-04
/// implements it to write tags, cover and lyrics into our own copies. It is never called for a local source's file.
pub trait TagHook: MaybeSend + MaybeSync {
    fn written<'a>(&'a self, version: VersionId, path: &'a str) -> BoxFut<'a, Result<(), CoreError>>;
}

/// Downloads and the playback cache. Cheap to clone; the worker ends when the last copy is dropped.
#[derive(Clone)]
pub struct Offline {
    inner: Arc<Inner>,
}

struct Inner {
    to: mpsc::UnboundedSender<worker::Command>,
    shared: Arc<Shared>,
    items: watch::Receiver<Vec<DownloadItem>>,
    loaded: watch::Receiver<bool>,
    _task: TaskHandle,
}

#[derive(Default)]
pub(crate) struct SharedPaths {
    /// Where the version plays from: a finished download, the old file of a replacement, or a cached copy.
    pub(crate) local: HashMap<VersionId, String>,
    /// Cached copies by version, so a `local_path` hit can mark them used.
    pub(crate) cache: HashMap<VersionId, String>,
}

pub(crate) struct Shared {
    pub(crate) dirs: Dirs,
    pub(crate) paths: Mutex<SharedPaths>,
    pub(crate) cache_limit: AtomicU64,
    pub(crate) cache_bytes: AtomicU64,
    pub(crate) allow_metered: AtomicBool,
    pub(crate) paused_all: AtomicBool,
    pub(crate) storage_full: AtomicBool,
    pub(crate) has_paused: AtomicBool,
    pub(crate) reserve_bytes: u64,
    pub(crate) free_bytes: Option<FreeBytes>,
}

impl Offline {
    pub fn new(config: OfflineConfig) -> Self {
        let (to, from) = mpsc::unbounded_channel();
        let (items_tx, items) = watch::channel(Vec::new());
        let (loaded_tx, loaded) = watch::channel(false);
        let limits = config.limits.clone();
        let shared = Arc::new(Shared {
            dirs: config.dirs.clone(),
            paths: Mutex::new(SharedPaths::default()),
            cache_limit: AtomicU64::new(limits.cache_bytes),
            cache_bytes: AtomicU64::new(0),
            allow_metered: AtomicBool::new(limits.metered_downloads),
            paused_all: AtomicBool::new(false),
            storage_full: AtomicBool::new(false),
            has_paused: AtomicBool::new(false),
            reserve_bytes: limits.reserve_bytes,
            free_bytes: limits.free_bytes,
        });
        let rt: Arc<dyn Runtime> = config.rt.clone();
        let task = rt.spawn(
            "offline",
            worker::run(config, from, items_tx, loaded_tx, shared.clone()),
        );
        Self {
            inner: Arc::new(Inner {
                to,
                shared,
                items,
                loaded,
                _task: task,
            }),
        }
    }

    /// Queues these versions for download at `quality`. Already finished versions are left alone, a different
    /// quality replaces the file once the new one is complete, and a cached copy is promoted without copying.
    pub fn enqueue(&self, versions: Vec<VersionId>, quality: Quality) {
        if !versions.is_empty() {
            let _ = self.inner.to.send(worker::Command::Enqueue { versions, quality });
        }
    }

    /// Stops a running or queued download and removes a finished one with its file.
    pub fn cancel(&self, version: VersionId) {
        self.remove(vec![version]);
    }

    /// Stops and removes the downloads of these versions with their files.
    pub fn remove(&self, versions: Vec<VersionId>) {
        if !versions.is_empty() {
            let _ = self.inner.to.send(worker::Command::Remove { versions });
        }
    }

    /// Where a version plays from locally: its finished download, the old file while it is replaced, or a cached copy.
    pub fn local_path(&self, version: VersionId) -> Option<String> {
        let (path, cached) = {
            let paths = lock(&self.inner.shared.paths);
            let path = paths.local.get(&version).cloned()?;
            let cached = paths.cache.get(&version).is_some_and(|entry| *entry == path);
            (path, cached)
        };
        if cached {
            let _ = self.inner.to.send(worker::Command::TouchCache { version });
        }
        Some(path)
    }

    /// In RAM mode, only explicit downloads may satisfy a disk lookup.
    /// Old playback copies may still be waiting for the worker to unlink them.
    pub fn download_path(&self, version: VersionId) -> Option<String> {
        let paths = lock(&self.inner.shared.paths);
        paths
            .local
            .get(&version)
            .filter(|_| !paths.cache.contains_key(&version))
            .cloned()
    }

    /// Keep temporary copies only for the last, current and prepared versions.
    /// An empty window retires disk copies when the player switches to RAM.
    pub fn retain_cache(&self, versions: [Option<VersionId>; 3]) {
        let _ = self.inner.to.send(worker::Command::RetainCache(versions));
    }

    /// Offers a finished stream that the player stored. It is copied at once, because the player removes it soon.
    pub fn offer_cache(&self, version: VersionId, file: String) {
        let _ = self.inner.to.send(worker::Command::OfferCache { version, file });
    }

    /// What is queued, running, finished, paused or failed, in the order they were chosen.
    pub fn items(&self) -> watch::Receiver<Vec<DownloadItem>> {
        self.inner.items.clone()
    }

    /// Finishes once the downloads and cached copies from the last run have been read back.
    pub fn ready(&self) -> BoxFut<'static, ()> {
        let mut loaded = self.inner.loaded.clone();
        Box::pin(async move {
            let done = { *loaded.borrow() };
            if done {
                return;
            }
            let _ = loaded.wait_for(|done| *done).await;
        })
    }

    /// Stops every queued and running download, keeping what is already on disk.
    pub fn pause_all(&self) {
        self.inner.shared.paused_all.store(true, Ordering::Relaxed);
        let _ = self.inner.to.send(worker::Command::PauseAll);
    }

    /// Queues everything that was paused again, including downloads paused because the disk was full.
    pub fn resume_all(&self) {
        self.inner.shared.paused_all.store(false, Ordering::Relaxed);
        let _ = self.inner.to.send(worker::Command::ResumeAll);
    }

    /// Clears unused playback copies and reports whether any were removed. The limit and downloads stay.
    pub async fn clear_cache(&self, playback: watch::Receiver<Arc<PlaybackSlice>>) -> Result<bool, CoreError> {
        let (reply, result) = oneshot::channel();
        let stopped = || CoreError::new(ErrorCode::Internal, "the offline worker has stopped");
        self.inner
            .to
            .send(worker::Command::ClearCache { playback, reply })
            .map_err(|_| stopped())?;
        result.await.map_err(|_| stopped())?
    }

    /// Changes the playback cache limit and evicts what no longer fits. Pinned downloads stay.
    pub fn set_cache_limit(&self, bytes: u64) {
        self.inner.shared.cache_limit.store(bytes, Ordering::Relaxed);
        let _ = self.inner.to.send(worker::Command::CacheLimitChanged);
    }

    /// Whether a metered network may be used for downloads.
    pub fn set_metered_downloads(&self, allowed: bool) {
        self.inner.shared.allow_metered.store(allowed, Ordering::Relaxed);
        let _ = self.inner.to.send(worker::Command::NetworkChanged);
    }

    /// Paused for the user, or because a download found the disk full.
    pub fn paused(&self) -> bool {
        self.inner.shared.paused_all.load(Ordering::Relaxed)
            || self.inner.shared.storage_full.load(Ordering::Relaxed)
            || self.inner.shared.has_paused.load(Ordering::Relaxed)
    }

    /// The cache limit in force now.
    pub fn cache_limit(&self) -> u64 {
        self.inner.shared.cache_limit.load(Ordering::Relaxed)
    }

    /// Bytes held by cached copies now.
    pub fn cache_bytes(&self) -> u64 {
        self.inner.shared.cache_bytes.load(Ordering::Relaxed)
    }

    /// Free space on the volume, when the platform reports it.
    pub fn free_bytes(&self) -> Option<u64> {
        let free = self.inner.shared.free_bytes.as_ref()?;
        (**free)()
    }
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn hide_error(error: CoreError, message: &'static str) -> CoreError {
    let CoreError { code, source, .. } = error;
    let out = CoreError::new(code, message);
    match source {
        Some(source) => out.from_source(source),
        None => out,
    }
}

fn trim_base(dir: &str) -> &str {
    dir.trim_end_matches(['/', '\\'])
}

pub(crate) fn downloads_root(dirs: &Dirs) -> String {
    downloads_root_for(&dirs.data)
}

pub(crate) fn downloads_root_for(data: &str) -> String {
    format!("{}/downloads", trim_base(data))
}

pub(crate) fn downloads_prefix(dirs: &Dirs) -> String {
    format!("{}/", downloads_root(dirs))
}

pub(crate) fn parts_dir(dirs: &Dirs) -> String {
    format!("{}/.parts", downloads_root(dirs))
}

pub(crate) fn part_name(version: VersionId) -> String {
    format!("{}.part", version.0)
}

pub(crate) fn part_path(dirs: &Dirs, version: VersionId) -> String {
    format!("{}/{}", parts_dir(dirs), part_name(version))
}

pub(crate) fn meta_path(dirs: &Dirs, version: VersionId) -> String {
    format!("{}/{}.json", parts_dir(dirs), version.0)
}

pub(crate) fn cache_key(version: VersionId) -> String {
    version.0.to_string()
}

pub(crate) fn cache_dir(dirs: &Dirs) -> String {
    format!("{}/playback", trim_base(&dirs.cache))
}

pub(crate) fn cache_path(dirs: &Dirs, version: VersionId, ext: &str) -> String {
    format!("{}/{}.{}", cache_dir(dirs), version.0, ext)
}

pub(crate) fn cache_temp_path(dirs: &Dirs, version: VersionId, ext: &str) -> String {
    format!("{}/.{}.{}.part", cache_dir(dirs), version.0, ext)
}

pub(crate) async fn file_len(files: &dyn Files, folder: &str, name: &str) -> Result<u64, CoreError> {
    let entries = files.list(folder).await?;
    Ok(entries
        .into_iter()
        .find(|entry| !entry.folder && entry.name == name)
        .map_or(0, |entry| entry.bytes))
}

pub(crate) async fn file_exists(files: &dyn Files, path: &str) -> bool {
    files.read_at(path, 0, 0).await.is_ok()
}

pub(crate) async fn remove_if_there(files: &dyn Files, path: &str) {
    match files.remove(path).await {
        Ok(()) => {}
        Err(error) if error.code == ErrorCode::NotFound => {}
        Err(error) => tracing::debug!(code = ?error.code, "a file could not be removed"),
    }
}

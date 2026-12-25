//! From a scan into the library.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, UnixMs};
use au_contracts::library::{LikeHook, Readings, UpsertStats};
use au_contracts::provider::{MediaProvider, RemoteTrack, ScanBatch, ScanSink, Stamp};
use au_contracts::rt::{BoxFut, Runtime};
use au_store::db::Db;
use au_store::library::LibraryRepo;
use au_store::sources::SourceRepo;
use tokio::sync::watch;

use crate::matching::key_track;

/// How much of a scan is done, as `SourceState::Syncing` shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanProgress {
    pub done: u32,
    pub total: Option<u32>,
}

/// What a finished scan did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanOutcome {
    pub stats: UpsertStats,
    pub missing: u32,
    pub cursor_saved: bool,
}

const EXPIRE_AFTER_MS: UnixMs = 30 * 24 * 60 * 60 * 1000;

/// Stops a running scan: whoever started it keeps a copy.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Turns what a provider scans into library rows.
#[derive(Clone)]
pub struct Ingest {
    db: Db,
    rt: Arc<dyn Runtime>,
    readings: Option<Arc<dyn Readings>>,
    likes: Option<Arc<dyn LikeHook>>,
}

impl Ingest {
    pub fn new(
        db: Db,
        rt: Arc<dyn Runtime>,
        readings: Option<Arc<dyn Readings>>,
        likes: Option<Arc<dyn LikeHook>>,
    ) -> Self {
        Self {
            db,
            rt,
            readings,
            likes,
        }
    }

    pub async fn run(
        &self,
        provider: &dyn MediaProvider,
        full: bool,
        progress: watch::Sender<ScanProgress>,
        cancel: CancelToken,
    ) -> Result<ScanOutcome, CoreError> {
        let source = provider.source();
        if cancel.cancelled() {
            let _ = progress.send_replace(ScanProgress::default());
            return Err(cancelled(source));
        }
        let library = LibraryRepo::new(self.db.clone());
        let sources = SourceRepo::new(self.db.clone());
        let began_at = self.rt.unix_ms();
        let since = if full { None } else { sources.cursor(source).await? };
        let unseen = if since.is_none() {
            Some(library.known(source).await?.into_keys().collect::<BTreeSet<String>>())
        } else {
            None
        };
        let mut sink = IngestSink {
            db: self.db.clone(),
            source,
            began_at,
            full,
            readings: self.readings.clone(),
            unseen,
            removed: BTreeSet::new(),
            written: self.likes.as_ref().map(|_| Vec::new()),
            stats: UpsertStats::default(),
            skipped: 0,
            progress,
            last_progress: ScanProgress::default(),
            cancel: cancel.clone(),
        };
        let result = provider.scan(since, &mut sink).await;
        let _ = sink.progress.send_replace(sink.last_progress);
        if sink.skipped > 0 {
            tracing::warn!(
                source = source.0,
                skipped = sink.skipped,
                "skipped scanned items without a usable title"
            );
        }
        if cancel.cancelled() {
            return Err(cancelled(source));
        }
        let cursor = result?;
        let missing_items: Vec<String> = match sink.unseen.take() {
            Some(unseen) => unseen.into_iter().collect(),
            None => std::mem::take(&mut sink.removed).into_iter().collect(),
        };
        let missing = u32::try_from(missing_items.len()).unwrap_or(u32::MAX);
        if !missing_items.is_empty() {
            library.missing(source, missing_items, began_at).await?;
        }
        let now = self.rt.unix_ms();
        library.expire(now.saturating_sub(EXPIRE_AFTER_MS)).await?;
        let mut cursor_to_save = Some(cursor);
        if let Some(likes) = &self.likes {
            let written = sink.written.take().unwrap_or_default();
            match likes.scanned(source, written, began_at).await {
                Ok(true) => {}
                Ok(false) => cursor_to_save = None,
                Err(error) => {
                    tracing::warn!(
                        code = ?error.code,
                        "the like check failed; keeping the previous scan cursor"
                    );
                    cursor_to_save = None;
                }
            }
        }
        let cursor_saved = cursor_to_save.is_some();
        sources.scanned(source, cursor_to_save, now).await?;
        Ok(ScanOutcome {
            stats: sink.stats,
            missing,
            cursor_saved,
        })
    }
}

struct IngestSink {
    db: Db,
    source: SourceId,
    began_at: UnixMs,
    /// Everything is read again, also what looks the same.
    full: bool,
    readings: Option<Arc<dyn Readings>>,
    /// Items known before a full scan. Anything left when it ends is missing.
    unseen: Option<BTreeSet<String>>,
    removed: BTreeSet<String>,
    written: Option<Vec<String>>,
    stats: UpsertStats,
    skipped: u32,
    progress: watch::Sender<ScanProgress>,
    last_progress: ScanProgress,
    cancel: CancelToken,
}

impl IngestSink {
    /// Whatever was said about it before: it is there.
    fn seen(&mut self, item: &str) {
        if let Some(unseen) = self.unseen.as_mut() {
            unseen.remove(item);
        }
        self.removed.remove(item);
    }
}

impl ScanSink for IngestSink {
    fn batch(&mut self, batch: ScanBatch) -> BoxFut<'_, Result<(), CoreError>> {
        Box::pin(async move {
            if self.cancel.cancelled() {
                return Err(cancelled(self.source));
            }
            let ScanBatch {
                upserts,
                removed,
                done,
                total,
            } = batch;
            if self.unseen.is_none() {
                self.removed.extend(removed);
            }
            let mut keyed = Vec::with_capacity(upserts.len());
            let mut skipped = 0u32;
            for mut track in upserts {
                self.seen(&track.item);
                if track.title.trim().is_empty() {
                    let title = title_from_file(&track);
                    if title.is_empty() {
                        skipped = skipped.saturating_add(1);
                        continue;
                    }
                    track.title = title;
                }
                if track.added_at.is_none() {
                    track.added_at = Some(self.began_at);
                }
                if let Some(written) = self.written.as_mut() {
                    written.push(track.item.clone());
                }
                keyed.push(key_track(self.source, &track, self.readings.as_deref()));
            }
            if !keyed.is_empty() {
                let stats = LibraryRepo::new(self.db.clone()).upsert(self.source, keyed).await?;
                self.stats.new_tracks = self.stats.new_tracks.saturating_add(stats.new_tracks);
                self.stats.new_versions = self.stats.new_versions.saturating_add(stats.new_versions);
                self.stats.updated = self.stats.updated.saturating_add(stats.updated);
                self.stats.unchanged = self.stats.unchanged.saturating_add(stats.unchanged);
            }
            if skipped > 0 {
                self.skipped = self.skipped.saturating_add(skipped);
            }
            self.last_progress = ScanProgress { done, total };
            let _ = self.progress.send_replace(self.last_progress);
            if self.cancel.cancelled() {
                return Err(cancelled(self.source));
            }
            Ok(())
        })
    }

    fn known(&mut self) -> BoxFut<'_, Result<BTreeMap<String, Stamp>, CoreError>> {
        Box::pin(async move {
            let mut known = LibraryRepo::new(self.db.clone()).known(self.source).await?;
            if self.full {
                // Without its size and date no file can pass for unchanged, so its tags are read again.
                known.values_mut().for_each(|stamp| *stamp = Stamp::default());
            }
            Ok(known)
        })
    }

    fn unchanged(&mut self, items: Vec<String>) -> BoxFut<'_, Result<(), CoreError>> {
        Box::pin(async move {
            if self.cancel.cancelled() {
                return Err(cancelled(self.source));
            }
            for item in &items {
                self.seen(item);
            }
            if items.is_empty() {
                return Ok(());
            }
            LibraryRepo::new(self.db.clone()).unchanged(self.source, items).await
        })
    }

    fn cancelled(&self) -> bool {
        self.cancel.cancelled()
    }
}

fn cancelled(source: SourceId) -> CoreError {
    CoreError::new(ErrorCode::Cancelled, "scan cancelled").from_source(source)
}

/// A title that was left empty falls back to the file name without its ending.
fn title_from_file(track: &RemoteTrack) -> String {
    let source = match track.path.as_deref() {
        Some(path) => path,
        None => track.item.as_str(),
    };
    file_stem(source).unwrap_or_default().to_owned()
}

fn file_stem(value: &str) -> Option<&str> {
    let name = value.rsplit(['/', '\\']).next().unwrap_or(value).trim();
    if name.is_empty() {
        return None;
    }
    let stem = match name.rfind('.') {
        Some(index) => &name[..index],
        None => name,
    };
    let stem = stem.trim();
    (!stem.is_empty()).then_some(stem)
}

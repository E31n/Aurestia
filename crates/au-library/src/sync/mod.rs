//! Keeps sources up to date in the background.
//!
//! One runtime task owns the plan: which source is due, how often it failed and what state each source is in. Every
//! scan runs in a task of its own, two at once at most, never two for the same source. A request for a source that is
//! already scanning is remembered and done after it; a full request stays full.
//!
//! Timers and tasks go through [`Runtime`] only, so the worker also builds for the browser. Dropping the
//! [`SyncWorker`] stops the plan and every scan.
//!
//! Schedule:
//! - local folders are scanned at start and when [`SyncWorker::folder_changed`] reports a change. Changes are batched:
//!   a scan starts after 2 s without another change and at most 30 s after the first;
//! - servers (every kind that is not local) are scanned every 30 minutes, counted from the stored last scan, and when
//!   the app got focus after 10 minutes away (only if the last scan is at least 10 minutes old);
//! - a failed source retries after 1, 5, 15 and then 60 minutes. [`SyncWorker::network_back`] retries an offline one at
//!   once;
//! - a source that needs a login stops retrying until [`SyncWorker::secret_changed`] says its secret is new.
//!
//! While audio is loading, every scan pauses between batches; a batch already being stored finishes first.
//!
//! The scan itself is [`Ingest::run`](crate::ingest::Ingest::run). This module only decides when it runs and publishes
//! [`SourceState`] for every source.

mod gate;
mod plan;

use std::sync::Arc;

use au_contracts::engine::SourceState;
use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::library::{LikeHook, Readings};
use au_contracts::provider::Providers;
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_store::db::Db;
use au_store::library::LibraryRepo;
use tokio::sync::{mpsc, watch};

use self::plan::Planner;
use crate::ingest::{Ingest, ScanOutcome, ScanProgress};

/// Owns the background plan and every scan it starts.
///
/// Created by the engine after opening the database and building the providers (wired by ENG-08), and dropped when
/// the engine stops. Dropping ends the plan task and every scan task with it.
pub struct SyncWorker {
    _planner: TaskHandle,
    db: Db,
    events: mpsc::UnboundedSender<Event>,
    states: watch::Sender<Vec<(SourceId, SourceState)>>,
    loading: watch::Sender<bool>,
}

impl SyncWorker {
    /// Starts the background plan. `reading` is the romanizer ingest uses for search readings, `likes` hears about every finished scan.
    ///
    /// Called by the engine (ENG-08) once per app session. Sources are read from the database by the plan task; the
    /// local folders are scanned at start, and servers that were never scanned or whose slot is over too.
    pub fn new(
        db: Db,
        rt: Arc<dyn Runtime>,
        providers: Arc<dyn Providers>,
        reading: Option<Arc<dyn Readings>>,
        likes: Option<Arc<dyn LikeHook>>,
    ) -> Self {
        let ingest = Ingest::new(db.clone(), rt.clone(), reading, likes);
        let (events, events_rx) = mpsc::unbounded_channel::<Event>();
        let (states, _) = watch::channel::<Vec<(SourceId, SourceState)>>(Vec::new());
        let (loading, _) = watch::channel::<bool>(false);
        let started_mono = rt.mono_ms();
        let planner = Planner::new(plan::Parts {
            db: db.clone(),
            rt: rt.clone(),
            providers,
            ingest,
            events: events_rx,
            events_tx: events.clone(),
            states: states.clone(),
            loading: loading.clone(),
            started_mono,
        });
        let _planner = rt.spawn("library-sync", Box::pin(planner.run()));
        Self {
            _planner,
            db,
            events,
            states,
            loading,
        }
    }

    /// Asks for a scan of `source` now. `full` ignores the stored cursor.
    ///
    /// A request for a source that is already scanning is remembered and done after that scan; a full request stays
    /// full even when a delta request arrives too. Requests for a disabled source or one waiting for a login are
    /// ignored. Called by ENG-08 for a manual refresh and after adding a source.
    pub fn request(&self, source: SourceId, full: bool) {
        let _ = self.events.send(Event::Request { source, full });
    }

    /// The state of every source the worker knows, updated as scans start, report progress, finish or fail.
    ///
    /// Begins empty and is filled when the plan task first reads the sources. Called by ENG-08 to fill
    /// `SourceStatus::state` in `SourcesSlice`.
    pub fn states(&self) -> watch::Receiver<Vec<(SourceId, SourceState)>> {
        self.states.subscribe()
    }

    /// Switches a source on or off in the library store (`LibraryRepo::set_enabled`), so its songs are hidden or
    /// shown at once without waiting for a scan, and tells the plan.
    ///
    /// Await it before answering a toggle so the library is already right when the handler returns. Called by ENG-08.
    pub fn set_enabled(&self, source: SourceId, on: bool) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let events = self.events.clone();
        Box::pin(async move {
            LibraryRepo::new(db).set_enabled(source, on).await?;
            let _ = events.send(Event::Enabled { source, on });
            Ok(())
        })
    }

    /// A folder of `source` changed. Changes come in bursts, so a scan starts after 2 s without another change and at
    /// most 30 s after the first, whichever comes first.
    ///
    /// Called by ENG-08 for every batch it receives from `LocalProvider::watch()`.
    pub fn folder_changed(&self, source: SourceId) {
        let _ = self.events.send(Event::FolderChanged { source });
    }

    /// The network is back. Sources that failed offline (or with another retryable error) are scanned at once instead
    /// of waiting for their retry slot.
    ///
    /// Called by ENG-08 when the platform network watch turns online again.
    pub fn network_back(&self) {
        let _ = self.events.send(Event::NetworkBack);
    }

    /// The app got focus. Server sources that were away for at least 10 minutes and whose last scan is at least 10
    /// minutes old are scanned at once; local folders are not.
    ///
    /// Called by ENG-08 when the main window gains focus.
    pub fn focused(&self) {
        let _ = self.events.send(Event::Focused);
    }

    /// Audio started or finished loading. While `loading` is true every scan pauses between batches; the batch being
    /// stored when it starts finishes and is kept. A paused scan whose source is removed stops at once.
    ///
    /// ENG-08 forwards the audio controller's loading flag here.
    pub fn audio_loading(&self, loading: bool) {
        let _ = self.loading.send_replace(loading);
    }

    /// The secret of `source` was replaced in the platform keychain. A source waiting for a login stops waiting and
    /// scans at once; failures and backoff counters of the source are reset.
    ///
    /// Called by ENG-08 after the new secret is stored.
    pub fn secret_changed(&self, source: SourceId) {
        let _ = self.events.send(Event::SecretChanged { source });
    }

    /// A source was removed. Its running scan is cancelled and stops within one batch, its pending requests and
    /// retries are dropped, its state disappears and nothing is scheduled for it again. The rows and the secret are
    /// removed by the caller (`LibraryRepo::remove_source`).
    ///
    /// Call this before `LibraryRepo::remove_source`; called by ENG-08.
    pub fn source_removed(&self, source: SourceId) {
        let _ = self.events.send(Event::Removed { source });
    }

    /// The settings or priority of `source` changed. Any scan in flight is cancelled, the stored source is read again
    /// and, if it is still enabled, a full scan of the new settings runs after the cancelled one.
    ///
    /// Called by ENG-08 after `SourceRepo::update` (and `LibraryRepo::switched` when priorities changed).
    pub fn source_switched(&self, source: SourceId) {
        let _ = self.events.send(Event::Switched { source });
    }
}

/// Everything that wakes the plan task. Sent by the methods of [`SyncWorker`] and by scan tasks.
pub(super) enum Event {
    Request {
        source: SourceId,
        full: bool,
    },
    FolderChanged {
        source: SourceId,
    },
    NetworkBack,
    Focused,
    SecretChanged {
        source: SourceId,
    },
    Removed {
        source: SourceId,
    },
    Switched {
        source: SourceId,
    },
    Enabled {
        source: SourceId,
        on: bool,
    },
    Progress {
        source: SourceId,
        scan_id: u64,
        progress: ScanProgress,
    },
    Finished {
        source: SourceId,
        scan_id: u64,
        result: Result<ScanOutcome, CoreError>,
    },
}

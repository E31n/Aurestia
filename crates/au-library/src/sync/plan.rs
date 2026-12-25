//! The plan task: when each source scans, how failures are retried, and the states published to the rest of the app.

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::engine::SourceState;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, UnixMs};
use au_contracts::provider::{Capabilities, MediaProvider, Providers, SourceKind};
use au_contracts::rt::{Runtime, TaskHandle};
use au_store::db::Db;
use au_store::sources::{SourceRepo, StoredSource};
use tokio::sync::{Notify, mpsc, watch};

use super::Event;
use super::gate::PausingProvider;
use crate::ingest::{CancelToken, Ingest, ScanOutcome, ScanProgress};

const MAX_SCANS: usize = 2;
const MINUTE_MS: u64 = 60_000;
const SERVER_INTERVAL_MS: u64 = 30 * MINUTE_MS;
const FOCUS_STALE_MS: u64 = 10 * MINUTE_MS;
const FOCUS_AWAY_MS: u64 = 10 * MINUTE_MS;
const BURST_QUIET_MS: u64 = 2_000;
const BURST_MAX_MS: u64 = 30_000;
const RETRY_LAST_MS: u64 = 60 * MINUTE_MS;
const RETRY_STEPS_MS: [u64; 4] = [MINUTE_MS, 5 * MINUTE_MS, 15 * MINUTE_MS, RETRY_LAST_MS];

/// The pieces the sync worker gives its plan task.
pub(super) struct Parts {
    pub(super) db: Db,
    pub(super) rt: Arc<dyn Runtime>,
    pub(super) providers: Arc<dyn Providers>,
    pub(super) ingest: Ingest,
    pub(super) events: mpsc::UnboundedReceiver<Event>,
    pub(super) events_tx: mpsc::UnboundedSender<Event>,
    pub(super) states: watch::Sender<Vec<(SourceId, SourceState)>>,
    pub(super) loading: watch::Sender<bool>,
    pub(super) started_mono: u64,
}

pub(super) struct Planner {
    db: Db,
    rt: Arc<dyn Runtime>,
    providers: Arc<dyn Providers>,
    ingest: Ingest,
    events: mpsc::UnboundedReceiver<Event>,
    events_tx: mpsc::UnboundedSender<Event>,
    states: watch::Sender<Vec<(SourceId, SourceState)>>,
    loading: watch::Sender<bool>,
    sources: BTreeMap<SourceId, Entry>,
    /// Requested scans that have not started, with whether they must be full.
    pending: BTreeMap<SourceId, bool>,
    running: BTreeMap<SourceId, Running>,
    next_scan_id: u64,
    last_focus: u64,
}

struct Entry {
    kind: SourceKind,
    enabled: bool,
    state: SourceState,
    last_sync_at: Option<UnixMs>,
    failures: u32,
    needs_login: bool,
    offline: bool,
    retry_at: Option<u64>,
    next_due: Option<u64>,
    burst_first: Option<u64>,
    burst_last: Option<u64>,
}

impl Entry {
    fn from_stored(stored: &StoredSource) -> Self {
        Self {
            kind: stored.config.kind,
            enabled: stored.config.enabled,
            state: SourceState::Idle,
            last_sync_at: stored.last_sync_at,
            failures: 0,
            needs_login: false,
            offline: false,
            retry_at: None,
            next_due: None,
            burst_first: None,
            burst_last: None,
        }
    }
}

struct Running {
    id: u64,
    token: CancelToken,
    wake: Arc<Notify>,
    /// A request that arrived while this scan ran; done right after it.
    after: Option<bool>,
    _handle: TaskHandle,
}

enum Wake {
    Event(Event),
    Timer,
    Closed,
}

impl Planner {
    pub(super) fn new(parts: Parts) -> Self {
        Self {
            db: parts.db,
            rt: parts.rt,
            providers: parts.providers,
            ingest: parts.ingest,
            events: parts.events,
            events_tx: parts.events_tx,
            states: parts.states,
            loading: parts.loading,
            sources: BTreeMap::new(),
            pending: BTreeMap::new(),
            running: BTreeMap::new(),
            next_scan_id: 0,
            last_focus: parts.started_mono,
        }
    }

    pub(super) async fn run(mut self) {
        self.load_initial().await;
        loop {
            self.fire_due();
            self.pump();
            self.publish();
            let now = self.rt.mono_ms();
            let delay = self.next_wake().map(|at| at.saturating_sub(now).max(1));
            match self.wait_for(delay).await {
                Wake::Event(event) => self.apply(event).await,
                Wake::Timer => {}
                Wake::Closed => break,
            }
        }
    }

    async fn load_initial(&mut self) {
        let stored = match SourceRepo::new(self.db.clone()).list().await {
            Ok(stored) => stored,
            Err(error) => {
                tracing::warn!(code = ?error.code, "could not list sources to sync");
                return;
            }
        };
        let now_mono = self.rt.mono_ms();
        let now_unix = self.rt.unix_ms();
        for source in stored {
            let id = source.config.id;
            let mut entry = Entry::from_stored(&source);
            if entry.enabled {
                match entry.kind {
                    SourceKind::Local => {
                        self.pending.insert(id, false);
                    }
                    _ => {
                        let delay = server_delay(now_unix, entry.last_sync_at);
                        if delay == 0 {
                            self.pending.insert(id, false);
                        } else {
                            entry.next_due = Some(now_mono.saturating_add(delay));
                        }
                    }
                }
            }
            self.sources.insert(id, entry);
        }
    }

    fn fire_due(&mut self) {
        let now = self.rt.mono_ms();
        let mut due: Vec<SourceId> = Vec::new();
        for (source, entry) in &mut self.sources {
            if !entry.enabled || entry.needs_login {
                continue;
            }
            let mut fire = false;
            if let (Some(first), Some(last)) = (entry.burst_first, entry.burst_last) {
                let at = last
                    .saturating_add(BURST_QUIET_MS)
                    .min(first.saturating_add(BURST_MAX_MS));
                if now >= at {
                    entry.burst_first = None;
                    entry.burst_last = None;
                    fire = true;
                }
            }
            if entry.retry_at.is_some_and(|at| now >= at) {
                entry.retry_at = None;
                fire = true;
            }
            if entry.next_due.is_some_and(|at| now >= at) {
                entry.next_due = None;
                fire = true;
            }
            if fire {
                due.push(*source);
            }
        }
        for source in due {
            self.ask(source, false);
        }
    }

    fn pump(&mut self) {
        while self.running.len() < MAX_SCANS {
            let next = self
                .pending
                .keys()
                .find(|source| !self.running.contains_key(source))
                .copied();
            let Some(source) = next else {
                break;
            };
            let Some(full) = self.pending.remove(&source) else {
                break;
            };
            self.start_scan(source, full);
        }
    }

    fn start_scan(&mut self, source: SourceId, full: bool) {
        let found: Option<Arc<dyn MediaProvider>> = self.providers.get(source);
        let Some(provider) = found else {
            tracing::debug!(source = source.0, "no provider to scan this source");
            return;
        };
        if !provider.capabilities().contains(Capabilities::INDEXABLE) {
            return;
        }
        let scan_id = self.next_scan_id.saturating_add(1);
        self.next_scan_id = scan_id;
        let token = CancelToken::new();
        let wake = Arc::new(Notify::new());
        let loading = self.loading.subscribe();
        {
            let Some(entry) = self.sources.get_mut(&source) else {
                return;
            };
            if !entry.enabled || entry.needs_login {
                return;
            }
            entry.state = SourceState::Syncing { done: 0, total: None };
            entry.retry_at = None;
            entry.next_due = None;
        }
        let ingest = self.ingest.clone();
        let events = self.events_tx.clone();
        let rt = self.rt.clone();
        let task_token = token.clone();
        let task_wake = wake.clone();
        let task = async move {
            let pausing = PausingProvider {
                inner: &*provider,
                loading,
                cancel: task_token.clone(),
                wake: task_wake,
            };
            let (progress_tx, mut progress_rx) = watch::channel(ScanProgress::default());
            let mut scan = Box::pin(ingest.run(&pausing, full, progress_tx, task_token));
            let result = loop {
                let closed = tokio::select! {
                    done = scan.as_mut() => break done,
                    changed = progress_rx.changed() => {
                        if changed.is_ok() {
                            let progress = *progress_rx.borrow_and_update();
                            let _ = events.send(Event::Progress { source, scan_id, progress });
                            false
                        } else {
                            true
                        }
                    }
                };
                if closed {
                    break scan.as_mut().await;
                }
            };
            let _ = events.send(Event::Finished {
                source,
                scan_id,
                result,
            });
        };
        let handle = rt.spawn("library-sync-scan", Box::pin(task));
        self.running.insert(
            source,
            Running {
                id: scan_id,
                token,
                wake,
                after: None,
                _handle: handle,
            },
        );
    }

    fn ask(&mut self, source: SourceId, full: bool) {
        let Some(entry) = self.sources.get(&source) else {
            return;
        };
        if !entry.enabled || entry.needs_login {
            return;
        }
        if let Some(run) = self.running.get_mut(&source) {
            run.after = Some(run.after.unwrap_or(false) | full);
        } else {
            self.pending
                .entry(source)
                .and_modify(|pending| *pending |= full)
                .or_insert(full);
        }
    }

    async fn apply(&mut self, event: Event) {
        match event {
            Event::Request { source, full } => {
                self.ensure_source(source).await;
                self.ask(source, full);
            }
            Event::FolderChanged { source } => {
                if self.ensure_source(source).await
                    && let Some(entry) = self.sources.get_mut(&source)
                    && entry.enabled
                    && !entry.needs_login
                {
                    let now = self.rt.mono_ms();
                    if entry.burst_first.is_none() {
                        entry.burst_first = Some(now);
                    }
                    entry.burst_last = Some(now);
                }
            }
            Event::NetworkBack => self.network_back(),
            Event::Focused => self.focused(),
            Event::SecretChanged { source } => self.secret_changed(source).await,
            Event::Removed { source } => self.removed(source),
            Event::Switched { source } => self.switched(source).await,
            Event::Enabled { source, on } => self.enabled(source, on).await,
            Event::Progress {
                source,
                scan_id,
                progress,
            } => {
                if self.running.get(&source).is_some_and(|run| run.id == scan_id)
                    && let Some(entry) = self.sources.get_mut(&source)
                {
                    entry.state = SourceState::Syncing {
                        done: progress.done,
                        total: progress.total,
                    };
                }
            }
            Event::Finished {
                source,
                scan_id,
                result,
            } => self.finished(source, scan_id, result),
        }
    }

    async fn ensure_source(&mut self, source: SourceId) -> bool {
        if self.sources.contains_key(&source) {
            return true;
        }
        match SourceRepo::new(self.db.clone()).get(source).await {
            Ok(stored) => {
                self.sources.insert(source, Entry::from_stored(&stored));
                true
            }
            Err(error) => {
                if error.code != ErrorCode::NotFound {
                    tracing::warn!(source = source.0, code = ?error.code, "could not read a source to sync");
                }
                false
            }
        }
    }

    fn network_back(&mut self) {
        let ids: Vec<SourceId> = self
            .sources
            .iter()
            .filter(|(_, entry)| {
                entry.enabled
                    && !entry.needs_login
                    && (entry.offline
                        || matches!(&entry.state, SourceState::Offline)
                        || matches!(&entry.state, SourceState::Failed { error } if error.retryable))
            })
            .map(|(source, _)| *source)
            .collect();
        for source in ids {
            if let Some(entry) = self.sources.get_mut(&source) {
                entry.offline = false;
                entry.failures = 0;
                entry.retry_at = None;
                entry.next_due = None;
            }
            self.ask(source, false);
        }
    }

    fn focused(&mut self) {
        let now = self.rt.mono_ms();
        let away = now.saturating_sub(self.last_focus);
        self.last_focus = now;
        if away < FOCUS_AWAY_MS {
            return;
        }
        let now_unix = self.rt.unix_ms();
        let ids: Vec<SourceId> = self
            .sources
            .iter()
            .filter(|(_, entry)| {
                entry.enabled
                    && !entry.needs_login
                    && !matches!(entry.kind, SourceKind::Local)
                    && entry
                        .last_sync_at
                        .is_none_or(|at| unix_gap_ms(now_unix, at) >= FOCUS_STALE_MS)
            })
            .map(|(source, _)| *source)
            .collect();
        for source in ids {
            if let Some(entry) = self.sources.get_mut(&source) {
                entry.retry_at = None;
                entry.next_due = None;
            }
            self.ask(source, false);
        }
    }

    async fn secret_changed(&mut self, source: SourceId) {
        if !self.ensure_source(source).await {
            return;
        }
        if let Some(entry) = self.sources.get_mut(&source) {
            entry.needs_login = false;
            entry.failures = 0;
            entry.offline = false;
            entry.retry_at = None;
            entry.next_due = None;
            entry.burst_first = None;
            entry.burst_last = None;
            if entry.enabled {
                entry.state = SourceState::Idle;
            }
        }
        if let Some(run) = self.running.get_mut(&source) {
            run.token.cancel();
            run.wake.notify_one();
        }
        self.ask(source, false);
    }

    fn removed(&mut self, source: SourceId) {
        self.sources.remove(&source);
        self.pending.remove(&source);
        if let Some(run) = self.running.get_mut(&source) {
            run.token.cancel();
            run.wake.notify_one();
            run.after = None;
        }
    }

    async fn switched(&mut self, source: SourceId) {
        let stored = match SourceRepo::new(self.db.clone()).get(source).await {
            Ok(stored) => stored,
            Err(_) => {
                self.removed(source);
                return;
            }
        };
        let enabled = stored.config.enabled;
        let kind = stored.config.kind;
        let last_sync = stored.last_sync_at;
        let entry = self
            .sources
            .entry(source)
            .or_insert_with(|| Entry::from_stored(&stored));
        entry.kind = kind;
        entry.enabled = enabled;
        entry.last_sync_at = last_sync;
        entry.failures = 0;
        entry.needs_login = false;
        entry.offline = false;
        entry.retry_at = None;
        entry.next_due = None;
        entry.burst_first = None;
        entry.burst_last = None;
        entry.state = SourceState::Idle;
        let running = self.running.contains_key(&source);
        if !enabled {
            self.pending.remove(&source);
            if let Some(run) = self.running.get_mut(&source) {
                run.token.cancel();
                run.wake.notify_one();
                run.after = None;
            }
        } else if running {
            if let Some(run) = self.running.get_mut(&source) {
                run.token.cancel();
                run.wake.notify_one();
                run.after = Some(true);
            }
        } else {
            self.pending.insert(source, true);
        }
    }

    async fn enabled(&mut self, source: SourceId, on: bool) {
        let previous = self.sources.get(&source).map(|entry| entry.enabled);
        if !self.ensure_source(source).await {
            return;
        }
        if previous == Some(on) {
            return;
        }
        let stored = match SourceRepo::new(self.db.clone()).get(source).await {
            Ok(stored) => stored,
            Err(_) => return,
        };
        let now_mono = self.rt.mono_ms();
        let now_unix = self.rt.unix_ms();
        let kind = stored.config.kind;
        let last_sync = stored.last_sync_at;
        let mut start_now = false;
        if let Some(entry) = self.sources.get_mut(&source) {
            entry.kind = kind;
            entry.enabled = on;
            entry.last_sync_at = last_sync;
            entry.failures = 0;
            entry.offline = false;
            entry.retry_at = None;
            entry.next_due = None;
            entry.burst_first = None;
            entry.burst_last = None;
            if !on {
                entry.state = SourceState::Idle;
            } else if entry.needs_login {
                entry.state = SourceState::NeedsLogin;
            } else {
                entry.state = SourceState::Idle;
                if matches!(kind, SourceKind::Local) {
                    start_now = last_sync.is_none();
                } else {
                    let delay = server_delay(now_unix, last_sync);
                    if delay == 0 {
                        start_now = true;
                    } else {
                        entry.next_due = Some(now_mono.saturating_add(delay));
                    }
                }
            }
        }
        if !on {
            self.pending.remove(&source);
            if let Some(run) = self.running.get_mut(&source) {
                run.token.cancel();
                run.wake.notify_one();
                run.after = None;
            }
        } else if start_now {
            self.ask(source, false);
        }
    }

    fn finished(&mut self, source: SourceId, scan_id: u64, result: Result<ScanOutcome, CoreError>) {
        if self.running.get(&source).is_none_or(|run| run.id != scan_id) {
            return;
        }
        let Some(run) = self.running.remove(&source) else {
            return;
        };
        let after = run.after;
        let now_mono = self.rt.mono_ms();
        let now_unix = self.rt.unix_ms();
        let Some(entry) = self.sources.get_mut(&source) else {
            return;
        };
        if !entry.enabled {
            if result.is_ok() {
                entry.last_sync_at = Some(now_unix);
            }
            return;
        }
        match result {
            Ok(_) => {
                entry.last_sync_at = Some(now_unix);
                entry.failures = 0;
                entry.needs_login = false;
                entry.offline = false;
                entry.retry_at = None;
                entry.state = SourceState::Idle;
                if matches!(entry.kind, SourceKind::Local) {
                    entry.next_due = None;
                } else {
                    entry.next_due = Some(now_mono.saturating_add(SERVER_INTERVAL_MS));
                }
            }
            Err(error) if error.code == ErrorCode::Cancelled => {
                entry.state = SourceState::Idle;
            }
            Err(error) if error.code == ErrorCode::Unauthorized => {
                entry.failures = 0;
                entry.needs_login = true;
                entry.offline = false;
                entry.retry_at = None;
                entry.next_due = None;
                entry.burst_first = None;
                entry.burst_last = None;
                entry.state = SourceState::NeedsLogin;
            }
            Err(error) => {
                let offline = error.code == ErrorCode::Offline;
                entry.offline = offline;
                entry.failures = entry.failures.saturating_add(1);
                let step = usize::try_from(entry.failures.saturating_sub(1)).unwrap_or(0);
                let delay = RETRY_STEPS_MS.get(step).copied().unwrap_or(RETRY_LAST_MS);
                entry.retry_at = Some(now_mono.saturating_add(delay));
                entry.next_due = None;
                entry.state = if offline {
                    SourceState::Offline
                } else {
                    SourceState::Failed {
                        error: attach_source(error, source),
                    }
                };
            }
        }
        if let Some(full) = after
            && self
                .sources
                .get(&source)
                .is_some_and(|entry| entry.enabled && !entry.needs_login)
        {
            self.ask(source, full);
        }
    }

    fn publish(&self) {
        let list: Vec<(SourceId, SourceState)> = self
            .sources
            .iter()
            .map(|(source, entry)| (*source, entry.state.clone()))
            .collect();
        if *self.states.borrow() != list {
            let _ = self.states.send_replace(list);
        }
    }

    fn next_wake(&self) -> Option<u64> {
        let mut next: Option<u64> = None;
        for entry in self.sources.values() {
            if !entry.enabled || entry.needs_login {
                continue;
            }
            if let (Some(first), Some(last)) = (entry.burst_first, entry.burst_last) {
                sooner(
                    &mut next,
                    last.saturating_add(BURST_QUIET_MS)
                        .min(first.saturating_add(BURST_MAX_MS)),
                );
            }
            if let Some(at) = entry.retry_at {
                sooner(&mut next, at);
            }
            if let Some(at) = entry.next_due {
                sooner(&mut next, at);
            }
        }
        next
    }

    async fn wait_for(&mut self, delay: Option<u64>) -> Wake {
        match delay {
            Some(ms) => {
                let rt = self.rt.clone();
                tokio::select! {
                    event = self.events.recv() => match event {
                        Some(event) => Wake::Event(event),
                        None => Wake::Closed,
                    },
                    () = rt.sleep_ms(ms) => Wake::Timer,
                }
            }
            None => match self.events.recv().await {
                Some(event) => Wake::Event(event),
                None => Wake::Closed,
            },
        }
    }
}

fn sooner(slot: &mut Option<u64>, at: u64) {
    *slot = Some((*slot).map_or(at, |current| current.min(at)));
}

fn unix_gap_ms(now: UnixMs, then: UnixMs) -> u64 {
    u64::try_from(now.saturating_sub(then)).unwrap_or(0)
}

fn server_delay(now: UnixMs, last: Option<UnixMs>) -> u64 {
    match last {
        None => 0,
        Some(at) => SERVER_INTERVAL_MS.saturating_sub(unix_gap_ms(now, at)),
    }
}

fn attach_source(error: CoreError, source: SourceId) -> CoreError {
    if error.r#source.is_some() {
        error
    } else {
        error.from_source(source)
    }
}

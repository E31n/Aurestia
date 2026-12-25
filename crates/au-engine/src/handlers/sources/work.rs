//! A scan may wait on a server or on audio. Cancellation must wake either wait, and removal must
//! also wait for the rest of ingest (including likes and the cursor) before deleting the source.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, Providers, ScanSink, SourceKind, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::BoxFut;
use tokio::sync::{mpsc, watch};

use super::Message;
use crate::spine::{EngineCx, ProviderSet};

#[derive(Default)]
pub(super) struct Active(Mutex<BTreeMap<SourceId, Signals>>);

#[derive(Default)]
struct Signals {
    scans: watch::Sender<()>,
    jobs: watch::Sender<()>,
}

impl Active {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<SourceId, Signals>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn open(&self, id: SourceId) {
        self.lock().entry(id).or_default();
    }

    pub(super) fn cancel_scan(&self, id: SourceId) {
        if let Some(signals) = self.lock().get(&id) {
            signals.scans.send_replace(());
        }
    }

    pub(super) async fn drain(&self, id: SourceId) {
        let signals = self.lock().remove(&id);
        if let Some(signals) = signals {
            signals.scans.send_replace(());
            signals.jobs.send_replace(());
            signals.scans.closed().await;
            signals.jobs.closed().await;
        }
    }
}

impl EngineCx {
    /// Take one before starting a download or sync for this source. Stop on `changed()` and drop
    /// the receiver after the last write. Removal waits for all receivers and refuses new jobs.
    pub fn source_work(&self, id: SourceId) -> Result<watch::Receiver<()>, CoreError> {
        self.state::<Active>()
            .lock()
            .get(&id)
            .map(|signals| signals.jobs.subscribe())
            .ok_or_else(|| cancelled(id))
    }
}

pub(super) fn cancelled(id: SourceId) -> CoreError {
    CoreError::new(ErrorCode::Cancelled, "source work stopped").from_source(id)
}

/// Only the planner sees these providers. Playback keeps the original, including a stream in use.
pub(super) struct ForSync {
    pub active: Arc<Active>,
    pub providers: Arc<ProviderSet>,
    pub messages: mpsc::UnboundedSender<Message>,
}

impl Providers for ForSync {
    fn get(&self, id: SourceId) -> Option<Arc<dyn MediaProvider>> {
        let stop = self.active.lock().get(&id)?.scans.subscribe();
        let provider = self.providers.get(id)?;
        if !provider.capabilities().contains(Capabilities::INDEXABLE) {
            return None;
        }
        Some(Arc::new(Scan {
            provider,
            stop,
            messages: self.messages.clone(),
            started: AtomicBool::new(false),
        }))
    }

    fn enabled(&self) -> Vec<Arc<dyn MediaProvider>> {
        self.providers
            .enabled()
            .into_iter()
            .filter_map(|p| self.get(p.source()))
            .collect()
    }
}

struct Scan {
    provider: Arc<dyn MediaProvider>,
    stop: watch::Receiver<()>,
    messages: mpsc::UnboundedSender<Message>,
    started: AtomicBool,
}

impl Drop for Scan {
    fn drop(&mut self) {
        // The planner holds its provider until Ingest::run returns. A watch of SourceState alone
        // can miss a whole fast scan or two scans that finish in the same millisecond.
        if self.started.load(Ordering::Relaxed) {
            let _ = self.messages.send(Message::Finished(self.source()));
        }
    }
}

impl MediaProvider for Scan {
    fn source(&self) -> SourceId {
        self.provider.source()
    }

    fn kind(&self) -> SourceKind {
        self.provider.kind()
    }

    fn capabilities(&self) -> Capabilities {
        self.provider.capabilities()
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        self.provider.health()
    }

    fn scan<'a>(
        &'a self,
        since: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async move {
            self.started.store(true, Ordering::Relaxed);
            let mut stop = self.stop.clone();
            tokio::select! {
                biased;
                _ = stop.changed() => Err(cancelled(self.source())),
                result = self.provider.scan(since, sink) => result,
            }
        })
    }

    fn resolve<'a>(&'a self, item: &'a str, request: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        self.provider.resolve(item, request)
    }
}

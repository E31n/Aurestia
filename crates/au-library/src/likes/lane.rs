//! One request per outbox key. Dropping its future also releases the key.

use std::collections::BTreeMap;
use std::future::poll_fn;
use std::task::Poll;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, UnixMs};
use au_contracts::library::{Outgoing, StateField};
use au_contracts::rt::{BoxFut, TaskHandle};
use au_store::outbox::{FailOutcome, OutboxEntry, OutboxNotice, retry_at};
use au_store::state::STATE_LANE;
use tokio::sync::{Mutex, watch};

use super::LikeSync;

const PERIOD_MS: u64 = 5 * 60 * 1000;
const TIMEOUT_MS: u64 = 30_000;
const PARALLEL: usize = 32;

#[derive(Debug, Default)]
pub struct SyncReport {
    pub failed: Vec<(SourceId, CoreError)>,
    pub dropped: Vec<OutboxNotice>,
}

// Only the sender lives in the request. Cancellation, failure and success
// all close the channel, so another flush can look up the latest entry.
pub(super) type Flights = Mutex<BTreeMap<String, watch::Receiver<()>>>;

struct Request {
    entry: OutboxEntry,
    _flight: watch::Sender<()>,
}

impl LikeSync {
    /// Start once per database. A restart also picks up durable offline changes.
    pub fn start(&self) -> TaskHandle {
        let sync = self.clone();
        self.rt.spawn(
            "like-sync",
            Box::pin(async move {
                loop {
                    match sync.drain(true).await {
                        Ok(report) => {
                            for (source, error) in report.failed {
                                tracing::warn!(source = source.0, code = ?error.code, "could not send song state");
                            }
                        }
                        Err(error) => tracing::warn!(code = ?error.code, "could not drain song state"),
                    }
                    let waiting = sync.outbox.due(STATE_LANE, UnixMs::MAX, 1).await;
                    if matches!(waiting, Ok(rows) if rows.is_empty()) {
                        sync.wakeup.notified().await;
                    } else {
                        tokio::select! {
                            biased;
                            _ = sync.wakeup.notified() => {}
                            _ = sync.rt.sleep_ms(PERIOD_MS) => {}
                        }
                    }
                }
            }),
        )
    }

    /// Called after the change and its entries have committed, or on reconnect.
    pub fn wake(&self) {
        self.wakeup.notify_one();
    }

    /// Attempt the entries due now. A simultaneous flush can send other
    /// fields immediately, then re-read any key that was already in flight.
    pub fn flush(&self) -> BoxFut<'_, Result<SyncReport, CoreError>> {
        Box::pin(self.drain(false))
    }

    async fn drain(&self, worker: bool) -> Result<SyncReport, CoreError> {
        let mut report = SyncReport::default();
        let mut jobs: Vec<Job<'_>> = Vec::new();
        let mut cutoff = self.rt.unix_ms();
        let mut refill = true;
        loop {
            if refill {
                let mut flights = self.flights.lock().await;
                // Prune before reading. A request that ends during the read
                // may already have retired the row in that snapshot.
                flights.retain(|_, rx| rx.has_changed().is_ok());
                let room = PARALLEL - jobs.len();
                let limit = u32::try_from(flights.len() + room).unwrap_or(u32::MAX);
                let due = self.outbox.due(STATE_LANE, cutoff, limit).await?;
                refill = due.len() == limit as usize;
                let mut busy = None;
                for entry in due {
                    let key = entry
                        .dedupe_key
                        .as_ref()
                        .ok_or_else(|| CoreError::new(ErrorCode::Corrupt, "song state has no outbox key"))?;
                    if let Some(rx) = flights.get(key) {
                        busy = Some(rx.clone());
                        refill = true;
                        continue;
                    }
                    let (tx, rx) = watch::channel(());
                    flights.insert(key.clone(), rx);
                    jobs.push(Box::pin(self.send(Request { entry, _flight: tx })));
                    if jobs.len() == PARALLEL {
                        refill = true;
                        break;
                    }
                }
                drop(flights);
                if jobs.is_empty() {
                    if let Some(mut rx) = busy {
                        let _ = rx.changed().await;
                        continue;
                    }
                    break;
                }
            }

            // New changes can start while an unrelated server is slow.
            let listen = worker && jobs.len() < PARALLEL;
            let (index, result) = tokio::select! {
                biased;
                result = next(&mut jobs) => result,
                _ = self.wakeup.notified(), if listen => {
                    cutoff = self.rt.unix_ms();
                    refill = true;
                    continue;
                }
            };
            drop(jobs.swap_remove(index));
            if let Some(failure) = result? {
                report.failed.push((failure.source, failure.error));
                if let Some(notice) = failure.dropped {
                    report.dropped.push(notice);
                }
            }
            if jobs.is_empty() && !refill {
                break;
            }
        }
        Ok(report)
    }

    async fn send(&self, request: Request) -> Result<Option<Failure>, CoreError> {
        let entry = &request.entry;
        let out: Outgoing = entry.payload()?;
        let answer = tokio::select! {
            biased;
            result = self.write(&out) => result,
            _ = self.rt.sleep_ms(TIMEOUT_MS) => Err(CoreError::new(ErrorCode::Timeout, "song state timed out")),
        };
        let now = self.rt.unix_ms();
        let Err(error) = answer else {
            self.state.confirmed(entry.id, out.version, out.field, now).await?;
            return Ok(None);
        };
        let mut dropped = None;
        match error.code {
            ErrorCode::PermissionDenied | ErrorCode::NotFound | ErrorCode::Unsupported | ErrorCode::InvalidInput => {
                self.outbox.succeed(entry.id).await?;
            }
            _ => {
                let retry = retry_at(now, entry.attempts.saturating_add(1));
                match self.outbox.fail(entry.id, retry).await? {
                    FailOutcome::Gone => return Ok(None),
                    FailOutcome::Waiting { .. } => {}
                    FailOutcome::Dropped(notice) => dropped = Some(notice),
                }
            }
        }
        Ok(Some(Failure {
            source: out.source,
            error,
            dropped,
        }))
    }

    async fn write(&self, out: &Outgoing) -> Result<(), CoreError> {
        let provider = self
            .providers
            .get(out.source)
            .ok_or_else(|| CoreError::new(ErrorCode::Offline, "song source is unavailable").from_source(out.source))?;
        match out.field {
            StateField::Liked { on } => provider.set_liked(&out.item, on).await,
            StateField::Rating { stars } => provider.set_rating(&out.item, stars).await,
            _ => Err(CoreError::new(ErrorCode::Unsupported, "unknown song state")),
        }
    }
}

// Poll on the caller's runtime, including in a browser. Dropping the
// flush cancels all outstanding provider calls and releases their keys.
type Job<'a> = BoxFut<'a, Result<Option<Failure>, CoreError>>;

async fn next(jobs: &mut [Job<'_>]) -> (usize, Result<Option<Failure>, CoreError>) {
    poll_fn(|cx| {
        for (i, job) in jobs.iter_mut().enumerate() {
            if let Poll::Ready(result) = job.as_mut().poll(cx) {
                return Poll::Ready((i, result));
            }
        }
        Poll::Pending
    })
    .await
}

struct Failure {
    source: SourceId,
    error: CoreError,
    dropped: Option<OutboxNotice>,
}

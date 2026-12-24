//! Per-host concurrency and politeness limits.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Service;
use au_contracts::rt::Runtime;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub(super) const MAX_PER_HOST: usize = 6;
pub(super) const ART_INTERVAL_MS: u64 = 1_000;

struct HostGates {
    slots: Arc<Semaphore>,
    /// The next moment an art request to this host may start.
    art: tokio::sync::Mutex<u64>,
}

impl HostGates {
    fn new() -> Self {
        Self {
            slots: Arc::new(Semaphore::new(MAX_PER_HOST)),
            art: tokio::sync::Mutex::new(0),
        }
    }
}

/// Gives out one of the six places per host, and paces `Service::Art` to one request per second per host.
pub(super) struct HostLimiter {
    hosts: Mutex<BTreeMap<String, Arc<HostGates>>>,
}

impl HostLimiter {
    pub(super) fn new() -> Self {
        Self {
            hosts: Mutex::new(BTreeMap::new()),
        }
    }

    fn gates_for(&self, host: &str) -> Arc<HostGates> {
        let mut hosts = lock(&self.hosts);
        hosts
            .entry(host.to_owned())
            .or_insert_with(|| Arc::new(HostGates::new()))
            .clone()
    }

    pub(super) async fn acquire(
        &self,
        rt: &dyn Runtime,
        host: &str,
        service: &Service,
    ) -> Result<OwnedSemaphorePermit, CoreError> {
        let gates = self.gates_for(host);
        if matches!(service, Service::Art) {
            // Hold the turn across the pause so two art requests cannot start together. The place is taken
            // before the next start is fixed, so the interval is measured from when a request really starts.
            let mut next = gates.art.lock().await;
            let now = rt.mono_ms();
            if *next > now {
                rt.sleep_ms(*next - now).await;
            }
            let permit = gates
                .slots
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| closed())?;
            *next = rt.mono_ms().saturating_add(ART_INTERVAL_MS);
            Ok(permit)
        } else {
            gates
                .slots
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| closed())
        }
    }
}

fn closed() -> CoreError {
    CoreError::new(ErrorCode::Internal, "the host limiter is closed")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

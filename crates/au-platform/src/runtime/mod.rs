//! Tasks and clocks on a real system.

use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};

static MONO_BASE: LazyLock<Instant> = LazyLock::new(Instant::now);

/// A Tokio runtime with four workers. Task names are accepted for symmetry with the contract; Tokio does not keep
/// names for spawned futures.
pub struct TokioRuntime {
    tasks: tokio::runtime::Handle,
    /// Only empty while it is dropped.
    runtime: Option<tokio::runtime::Runtime>,
}

impl TokioRuntime {
    pub fn new() -> Result<Arc<Self>, CoreError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("aurestia-worker")
            .enable_all()
            .build()
            .map_err(|_| CoreError::new(ErrorCode::Internal, "cannot start the task runtime"))?;
        Ok(Arc::new(Self {
            tasks: runtime.handle().clone(),
            runtime: Some(runtime),
        }))
    }
}

impl Drop for TokioRuntime {
    fn drop(&mut self) {
        // The last owner may be one of its own tasks, which must not wait for all the others.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Runtime for TokioRuntime {
    fn spawn(&self, name: &'static str, task: BoxFut<'static, ()>) -> TaskHandle {
        let _ = name;
        let handle = self.tasks.spawn(task);
        TaskHandle::new(move || handle.abort())
    }

    fn sleep_ms(&self, ms: u64) -> BoxFut<'static, ()> {
        Box::pin(tokio::time::sleep(Duration::from_millis(ms)))
    }

    fn unix_ms(&self) -> UnixMs {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| {
            UnixMs::try_from(elapsed.as_millis()).unwrap_or(UnixMs::MAX)
        })
    }

    fn mono_ms(&self) -> u64 {
        u64::try_from(MONO_BASE.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

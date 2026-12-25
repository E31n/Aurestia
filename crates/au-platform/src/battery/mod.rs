//! Battery level and whether the machine runs on mains.
//!
//! The battery is read every few seconds. A change of only the percentage while the charging flag stays the same
//! is reported at most once a minute; other changes and the first value are reported as soon as they are read.

use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use au_contracts::error::CoreError;
use au_contracts::platform::Battery;
use au_contracts::rt::{Runtime, TaskHandle};
use tokio::sync::watch;

use crate::runtime::TokioRuntime;

mod native;

/// How often the battery is read.
const POLL_MS: u64 = 15_000;
/// The shortest distance between two reports when only the percentage changed.
const MINOR_STEP_MS: u64 = 60_000;

/// The battery, behind a small trait so tests can run against a fake one.
pub trait System: Send + Sync + 'static {
    /// The battery now, or `None` when the machine runs on mains only.
    fn read(&self) -> Result<Option<Battery>, CoreError>;
}

/// A running watch. Dropping it stops the task; dropping every receiver does the same.
pub struct Watch<T> {
    pub receiver: watch::Receiver<T>,
    _task: TaskHandle,
}

/// Reports the battery level, or `None` on mains only.
///
/// All receivers share one background watch. It stops when the last receiver goes away, and the next call starts it
/// again.
pub fn watch() -> watch::Receiver<Option<Battery>> {
    static SHARED: LazyLock<Arc<Shared>> = LazyLock::new(Shared::new);
    SHARED.subscribe()
}

/// Starts watching `system` on `runtime`'s clock. Tests use this with a fake system and a `FakeRuntime`.
pub fn watch_with(runtime: Arc<dyn Runtime>, system: Arc<dyn System>) -> Watch<Option<Battery>> {
    let (sender, receiver) = watch::channel(None);
    let clock = Arc::clone(&runtime);
    let task = runtime.spawn(
        "battery-watch",
        Box::pin(async move {
            let _ = run_session(sender, clock, system).await;
        }),
    );
    Watch { receiver, _task: task }
}

struct Shared {
    sender: watch::Sender<Option<Battery>>,
    active: Mutex<bool>,
    backend: Option<Backend>,
}

struct Backend {
    runtime: Arc<dyn Runtime>,
    system: Arc<dyn System>,
}

impl Shared {
    fn new() -> Arc<Self> {
        let sender = watch::channel(None).0;
        let backend = match TokioRuntime::new() {
            Ok(runtime) => {
                let runtime: Arc<dyn Runtime> = runtime;
                let system: Arc<dyn System> = Arc::new(native::Native);
                Some(Backend { runtime, system })
            }
            Err(error) => {
                tracing::warn!(%error, "cannot start the clock for battery changes");
                None
            }
        };
        Arc::new(Self {
            sender,
            active: Mutex::new(false),
            backend,
        })
    }

    fn subscribe(self: &Arc<Self>) -> watch::Receiver<Option<Battery>> {
        let mut active = lock(&self.active);
        let receiver = self.sender.subscribe();
        if !*active {
            if let Some(backend) = &self.backend {
                *active = true;
                let shared = Arc::clone(self);
                let runtime = Arc::clone(&backend.runtime);
                let system = Arc::clone(&backend.system);
                let clock = Arc::clone(&runtime);
                runtime
                    .spawn("battery-watch", Box::pin(shared_task(shared, clock, system)))
                    .detach();
            }
        }
        receiver
    }
}

async fn shared_task(shared: Arc<Shared>, runtime: Arc<dyn Runtime>, system: Arc<dyn System>) {
    loop {
        run_session(shared.sender.clone(), Arc::clone(&runtime), Arc::clone(&system)).await;
        let mut active = lock(&shared.active);
        if shared.sender.receiver_count() == 0 {
            *active = false;
            return;
        }
    }
}

async fn run_session(sender: watch::Sender<Option<Battery>>, runtime: Arc<dyn Runtime>, system: Arc<dyn System>) {
    let mut published: Option<Battery> = None;
    if let Some(value) = read(system.as_ref()) {
        publish(&sender, value);
        published = value;
    }
    let mut last_sent = runtime.mono_ms();

    loop {
        tokio::select! {
            biased;
            () = sender.closed() => return,
            () = runtime.sleep_ms(POLL_MS) => {}
        }
        let Some(value) = read(system.as_ref()) else {
            continue;
        };
        if value == published {
            continue;
        }
        let now = runtime.mono_ms();
        if allowed(published, value, now, last_sent) {
            publish(&sender, value);
            published = value;
            last_sent = now;
        }
    }
}

fn read(system: &dyn System) -> Option<Option<Battery>> {
    match system.read() {
        Ok(value) => Some(value),
        Err(error) => {
            tracing::debug!(%error, "cannot read the battery");
            None
        }
    }
}

/// Whether a change may be sent now: a different charging flag, mains appearing or going, or a minute since the last
/// report for a percentage-only change.
fn allowed(published: Option<Battery>, next: Option<Battery>, now: u64, last_sent: u64) -> bool {
    match (published, next) {
        (Some(old), Some(new)) if old.charging == new.charging => {
            now.saturating_sub(last_sent) >= MINOR_STEP_MS
        }
        _ => true,
    }
}

fn publish(sender: &watch::Sender<Option<Battery>>, value: Option<Battery>) {
    sender.send_if_modified(|current| {
        if *current == value {
            false
        } else {
            *current = value;
            true
        }
    });
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

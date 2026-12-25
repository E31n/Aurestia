//! Metered, free or offline, and whether this device has a route at all.
//!
//! A change must hold for three seconds before it is reported, so a brief drop does not make the player change
//! quality. The system behind [`System`] reports its own raw state; tests run against a fake one.

use std::sync::Arc;

use au_contracts::error::CoreError;
use au_contracts::platform::Network;
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use tokio::sync::{mpsc, watch};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod other;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use self::linux::Native;
#[cfg(target_os = "macos")]
use self::macos::Native;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
use self::other::Native;
#[cfg(windows)]
use self::windows::Native;

/// How long a change must hold before it is reported.
const SMOOTH_MS: u64 = 3_000;

/// The system's own answer, before smoothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// A route exists, and data is free.
    Unmetered,
    /// A route exists, and data costs money.
    Metered,
    /// A route exists, and whether data costs money is unknown.
    Unknown,
    /// No route at all.
    Offline,
}

fn map(status: Status) -> Network {
    match status {
        Status::Unmetered | Status::Unknown => Network::Unmetered,
        Status::Metered => Network::Metered,
        Status::Offline => Network::Offline,
    }
}

/// Wakes a watcher from any thread. [`Notifier::notify`] only sends on a channel and never blocks.
#[derive(Clone, Debug)]
pub struct Notifier(mpsc::UnboundedSender<()>);

impl Notifier {
    /// Tells the watcher to read the state again.
    pub fn notify(&self) {
        let _ = self.0.send(());
    }
}

type Unregister = Box<dyn FnOnce() + Send + Sync + 'static>;

/// A registration a [`System`] made. Dropping it unregisters.
pub struct Subscription(Option<Unregister>);

impl Subscription {
    /// Wraps the action that unregisters when this value is dropped.
    pub fn new(unregister: impl FnOnce() + Send + Sync + 'static) -> Self {
        Self(Some(Box::new(unregister)))
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(unregister) = self.0.take() {
            unregister();
        }
    }
}

/// The system's network state, behind a small trait so tests can run against a fake one.
pub trait System: Send + Sync + 'static {
    /// Reads the state now.
    fn state(&self) -> BoxFut<'_, Status>;
    /// Registers `notify` for changes. The system may call it on any thread; it must not block.
    fn subscribe(&self, notify: Notifier) -> BoxFut<'_, Result<Subscription, CoreError>>;
}

/// A running watch. Dropping it stops the task and unregisters the system callback; dropping every receiver does
/// the same.
pub struct Watch<T> {
    pub receiver: watch::Receiver<T>,
    _task: TaskHandle,
}

/// Watches whether this machine is online and whether its data costs money.
pub fn watch(runtime: Arc<dyn Runtime>) -> Watch<Network> {
    let system = Arc::new(Native::new(runtime.clone()));
    watch_with(runtime, system)
}

/// Starts watching `system` on `runtime`'s clock. Tests use this with a fake system and a `FakeRuntime`.
pub fn watch_with(runtime: Arc<dyn Runtime>, system: Arc<dyn System>) -> Watch<Network> {
    let (sender, receiver) = watch::channel(Network::Unmetered);
    let clock = Arc::clone(&runtime);
    let task = runtime.spawn(
        "network-watch",
        Box::pin(async move {
            run_session(sender, clock, system).await;
        }),
    );
    Watch { receiver, _task: task }
}

async fn run_session(
    sender: watch::Sender<Network>,
    runtime: Arc<dyn Runtime>,
    system: Arc<dyn System>,
) {
    let (events_tx, mut events) = mpsc::unbounded_channel();
    let _guard = match system.subscribe(Notifier(events_tx)).await {
        Ok(subscription) => subscription,
        Err(error) => {
            tracing::debug!(%error, "cannot watch the network state");
            publish(&sender, map(system.state().await));
            return;
        }
    };
    let initial = map(system.state().await);
    publish(&sender, initial);
    let mut published = initial;
    let mut pending: Option<(Network, u64)> = None;

    loop {
        if let Some((candidate, deadline)) = pending {
            let now = runtime.mono_ms();
            if now >= deadline {
                publish(&sender, candidate);
                published = candidate;
                pending = None;
                continue;
            }
            let wait = runtime.sleep_ms(deadline - now);
            tokio::select! {
                biased;
                () = sender.closed() => return,
                () = wait => {
                    publish(&sender, candidate);
                    published = candidate;
                    pending = None;
                }
                event = events.recv() => {
                    if event.is_none() {
                        return;
                    }
                    let observed = map(system.state().await);
                    pending = next_pending(observed, published, candidate, deadline, runtime.mono_ms());
                }
            }
        } else {
            tokio::select! {
                biased;
                () = sender.closed() => return,
                event = events.recv() => {
                    if event.is_none() {
                        return;
                    }
                    let observed = map(system.state().await);
                    if observed != published {
                        pending = Some((observed, runtime.mono_ms().saturating_add(SMOOTH_MS)));
                    }
                }
            }
        }
    }
}

/// What to wait for after reading `observed` while `candidate` was already waiting until `deadline`.
fn next_pending(
    observed: Network,
    published: Network,
    candidate: Network,
    deadline: u64,
    now: u64,
) -> Option<(Network, u64)> {
    if observed == published {
        None
    } else if observed == candidate {
        Some((candidate, deadline))
    } else {
        Some((observed, now.saturating_add(SMOOTH_MS)))
    }
}

fn publish(sender: &watch::Sender<Network>, value: Network) {
    sender.send_if_modified(|current| {
        if *current == value {
            false
        } else {
            *current = value;
            true
        }
    });
}

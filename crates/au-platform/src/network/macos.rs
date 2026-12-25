//! Whether macOS has a route, and a poll for changes.
//!
//! The standard macOS reachability API reports routes, not whether data costs money. A reachable network is
//! therefore reported as unknown cost, which the watcher treats as unmetered.

use std::net::UdpSocket;
use std::sync::Arc;

use au_contracts::error::CoreError;
use au_contracts::rt::{BoxFut, Runtime};

use super::{Notifier, Status, Subscription, System};

/// How often the route is checked for changes.
const POLL_MS: u64 = 5_000;

pub(super) struct Native {
    runtime: Arc<dyn Runtime>,
}

impl Native {
    pub(super) fn new(runtime: Arc<dyn Runtime>) -> Self {
        Self { runtime }
    }
}

impl System for Native {
    fn state(&self) -> BoxFut<'_, Status> {
        Box::pin(std::future::ready(read_state()))
    }

    fn subscribe(&self, notify: Notifier) -> BoxFut<'_, Result<Subscription, CoreError>> {
        Box::pin(async move {
            let runtime = Arc::clone(&self.runtime);
            let task = runtime.spawn(
                "network-watch",
                Box::pin(async move {
                    let mut last = read_state();
                    loop {
                        runtime.sleep_ms(POLL_MS).await;
                        let now = read_state();
                        if now != last {
                            last = now;
                            notify.notify();
                        }
                    }
                }),
            );
            Ok(Subscription::new(move || drop(task)))
        })
    }
}

fn read_state() -> Status {
    if has_route() {
        Status::Unknown
    } else {
        Status::Offline
    }
}

/// A UDP connect sends nothing; it only asks the routing table whether it has a route for the address.
fn has_route() -> bool {
    let ipv4 = UdpSocket::bind("0.0.0.0:0")
        .ok()
        .and_then(|socket| socket.connect("192.0.2.1:9").ok());
    if ipv4.is_some() {
        return true;
    }
    UdpSocket::bind("[::]:0")
        .ok()
        .and_then(|socket| socket.connect("[2001:db8::1]:9").ok())
        .is_some()
}

//! Metered, free or offline.

use std::sync::LazyLock;

use au_contracts::platform::Network;
use tokio::sync::watch;

static SENDER: LazyLock<watch::Sender<Network>> = LazyLock::new(|| watch::Sender::new(Network::Unmetered));

/// A stub until PLT-03: the desktop always reports a free connection.
pub fn watch() -> watch::Receiver<Network> {
    SENDER.subscribe()
}

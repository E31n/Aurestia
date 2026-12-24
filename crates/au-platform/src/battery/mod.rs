//! Battery level.

use std::sync::LazyLock;

use au_contracts::platform::Battery;
use tokio::sync::watch;

static SENDER: LazyLock<watch::Sender<Option<Battery>>> = LazyLock::new(|| watch::Sender::new(None));

/// A stub until PLT-03: the desktop reports no battery.
pub fn watch() -> watch::Receiver<Option<Battery>> {
    SENDER.subscribe()
}

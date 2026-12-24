use std::sync::Arc;

use tokio::sync::watch;

/// Record of the newest page acknowledgement for one slice or watched frame.
///
/// The engine's side sends one message and waits for its number here before sending another, so there is never
/// more than one message under way for the same stream.
pub(crate) struct AckFlow {
    last: watch::Sender<u64>,
}

impl AckFlow {
    pub(crate) fn new() -> Arc<Self> {
        let (last, _) = watch::channel(0);
        Arc::new(Self { last })
    }

    pub(crate) fn ack(&self, seq: u64) {
        self.last.send_if_modified(|last| {
            if seq <= *last {
                return false;
            }
            *last = seq;
            true
        });
    }

    pub(crate) async fn wait_for(&self, seq: u64) {
        let mut last = self.last.subscribe();
        loop {
            if *last.borrow_and_update() >= seq {
                return;
            }
            if last.changed().await.is_err() {
                return;
            }
        }
    }
}

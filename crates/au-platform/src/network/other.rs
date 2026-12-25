//! A system without a network source reports an unknown connection.

use std::sync::Arc;

use au_contracts::error::CoreError;
use au_contracts::rt::{BoxFut, Runtime};

use super::{Notifier, Status, Subscription, System};

pub(super) struct Native;

impl Native {
    pub(super) fn new(_runtime: Arc<dyn Runtime>) -> Self {
        Self
    }
}

impl System for Native {
    fn state(&self) -> BoxFut<'_, Status> {
        Box::pin(std::future::ready(Status::Unknown))
    }

    fn subscribe(&self, _notify: Notifier) -> BoxFut<'_, Result<Subscription, CoreError>> {
        Box::pin(std::future::ready(Ok::<Subscription, CoreError>(Subscription::new(
            || {},
        ))))
    }
}

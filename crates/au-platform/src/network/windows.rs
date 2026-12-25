//! Windows network cost through `NetworkInformation`.

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::{BoxFut, Runtime};
use windows::Networking::Connectivity::{
    NetworkConnectivityLevel, NetworkCostType, NetworkInformation, NetworkStatusChangedEventHandler,
};

use super::{Notifier, Status, Subscription, System};

pub(super) struct Native;

impl Native {
    pub(super) fn new(_runtime: Arc<dyn Runtime>) -> Self {
        Self
    }
}

impl System for Native {
    fn state(&self) -> BoxFut<'_, Status> {
        Box::pin(std::future::ready(read_state()))
    }

    fn subscribe(&self, notify: Notifier) -> BoxFut<'_, Result<Subscription, CoreError>> {
        Box::pin(std::future::ready(register(notify)))
    }
}

fn read_state() -> Status {
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
        return Status::Offline;
    };
    match profile.GetNetworkConnectivityLevel() {
        Ok(level) if level != NetworkConnectivityLevel::None => {}
        _ => return Status::Offline,
    }
    let Ok(cost) = profile.GetConnectionCost().and_then(|cost| cost.NetworkCostType()) else {
        return Status::Unknown;
    };
    if cost == NetworkCostType::Fixed || cost == NetworkCostType::Variable {
        Status::Metered
    } else if cost == NetworkCostType::Unrestricted {
        Status::Unmetered
    } else {
        Status::Unknown
    }
}

fn register(notify: Notifier) -> Result<Subscription, CoreError> {
    let handler = NetworkStatusChangedEventHandler::new(move |_| -> windows::core::Result<()> {
        notify.notify();
        Ok(())
    });
    let cookie = NetworkInformation::NetworkStatusChanged(&handler)
        .map_err(|_| CoreError::new(ErrorCode::Internal, "cannot watch the network state"))?;
    Ok(Subscription::new(move || {
        let _ = NetworkInformation::RemoveNetworkStatusChanged(cookie);
    }))
}

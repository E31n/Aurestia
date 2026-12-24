//! The system slice: what the device says, and what broke in here.

use au_contracts::engine::{SystemSlice, SystemWarning};
use au_contracts::rt::TaskHandle;
use au_store::db::Recovered;
use tokio::sync::watch;

use super::cx::EngineCx;
use super::lock;

pub(super) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    refresh(cx); // right from the first moment
    match cx.db().ok().and_then(|db| db.recovered()) {
        Some(Recovered::Backup { from }) => cx.warn(SystemWarning::DatabaseRestored { from }),
        Some(Recovered::Empty) => cx.warn(SystemWarning::DatabaseRebuilt),
        None => {}
    }
    Some(cx.spawn(follow(cx.clone())))
}

async fn follow(cx: EngineCx) {
    let mut network = cx.platform.network();
    let mut battery = cx.platform.battery();
    let mut warnings = cx.platform.warnings();
    loop {
        refresh(&cx);
        tokio::select! {
            biased;
            () = cx.stopping() => return,
            () = news(&mut network) => {}
            () = news(&mut battery) => {}
            () = news(&mut warnings) => {}
        }
    }
}

/// Never comes back when nobody is there who could send anything: not every device can tell its battery or network.
async fn news<T>(from: &mut watch::Receiver<T>) {
    if from.changed().await.is_err() {
        std::future::pending().await
    }
}

/// Puts the slice together anew. All of it is read inside `update`, so the last one to come here has the newest of
/// everything.
pub(super) fn refresh(cx: &EngineCx) {
    cx.slices.system.update(|system| {
        let mut warnings = cx.platform.warnings().borrow().clone();
        warnings.extend(lock(&cx.shared.warnings).iter().cloned());
        *system = SystemSlice {
            network: *cx.platform.network().borrow(),
            battery: *cx.platform.battery().borrow(),
            version: env!("CARGO_PKG_VERSION").into(),
            warnings,
        };
    });
}

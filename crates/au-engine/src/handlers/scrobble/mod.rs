//! Logins and telling services what was played.

mod keys;
mod listen;
mod live;
mod login;
mod send;
mod state;

use au_contracts::engine::SettingsIntent;
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;
use au_scrobble::Queue;

use crate::spine::EngineCx;

pub use self::keys::LastFmKeys;

/// A service can have multiple accounts over the lifetime of the database.
/// Never assign an old unscoped outbox to whoever happens to sign in next.
/// The stable name comes from the service, never from a token or form field.
fn account_lane(service: &str, account: &au_scrobble::Account) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    let mut lane = format!("{service}:");
    for byte in Sha256::digest(account.name().as_bytes()) {
        let _ = write!(lane, "{byte:02x}");
    }
    lane
}

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    let db = cx.db().ok()?.clone();
    cx.net().ok()?;
    let events = cx.listen();
    cx.spawn(live::run(cx.clone())).detach();
    let state = state::of(cx);
    let queue = Queue::new(db);
    let hold = cx.hold();
    let listener = cx.spawn(listen::run(cx.clone(), state.clone(), queue.clone(), events, hold));
    cx.spawn(send::listenbrainz(cx.clone(), state.clone(), queue.clone()))
        .detach();
    cx.spawn(send::lastfm(cx.clone(), state.clone(), queue.clone()))
        .detach();
    cx.spawn(send::server(cx.clone(), state, queue)).detach();
    Some(listener)
}

/// `Login` and `Logout`.
pub(crate) async fn handle(cx: &EngineCx, intent: SettingsIntent) -> Result<(), CoreError> {
    login::handle(cx, intent).await
}

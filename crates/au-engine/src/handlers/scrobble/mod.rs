//! Logins and telling services what was played.

mod keys;
mod listen;
mod login;
mod send;
mod state;

use au_contracts::engine::SettingsIntent;
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;
use au_scrobble::Queue;

use crate::spine::EngineCx;

pub use self::keys::LastFmKeys;

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    let db = cx.db().ok()?.clone();
    cx.net().ok()?;
    let events = cx.listen();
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

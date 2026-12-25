//! Playlists: local or on a server, edited at once and synced in the background.

mod listen;
mod mutate;

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use au_contracts::engine::{NoticeLevel, PlaylistIntent};
use au_contracts::error::CoreError;
use au_contracts::ids::{PlaylistId, TrackId};
use au_contracts::rt::TaskHandle;
use au_library::playlist_sync::{Choice, PlaylistSync, SyncReport};

use crate::spine::{EngineCx, notice, unfilled};

/// What this module remembers between calls.
#[derive(Default)]
struct State {
    sync: OnceLock<PlaylistSync>,
    /// The last add that was refused because its songs were already there, and the songs it named.
    refused: Mutex<Option<PendingAdd>>,
}

#[derive(Clone, PartialEq, Eq)]
struct PendingAdd {
    id: PlaylistId,
    tracks: Vec<TrackId>,
}

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    if cx.db().is_err() {
        return None;
    }
    let events = cx.listen();
    Some(cx.spawn(listen::run(cx.clone(), events)))
}

/// All but `SaveSmart`.
pub(crate) async fn handle(cx: &EngineCx, intent: PlaylistIntent) -> Result<(), CoreError> {
    match intent {
        PlaylistIntent::SaveSmart { .. } => unfilled(),
        PlaylistIntent::KeepMine { id } => {
            let sync = syncer(cx)?;
            resolve_later(cx, sync, id, Choice::KeepMine);
            Ok(())
        }
        PlaylistIntent::TakeTheirs { id } => {
            let sync = syncer(cx)?;
            resolve_later(cx, sync, id, Choice::TakeTheirs);
            Ok(())
        }
        intent => mutate::handle(cx, intent).await,
    }
}

/// The one sync worker of the engine, so every part shares its locks.
fn syncer(cx: &EngineCx) -> Result<PlaylistSync, CoreError> {
    let db = cx.db()?.clone();
    let state = cx.state::<State>();
    Ok(state
        .sync
        .get_or_init(|| PlaylistSync::new(db, cx.providers.clone(), cx.rt.clone()))
        .clone())
}

fn resolve_later(cx: &EngineCx, sync: PlaylistSync, id: PlaylistId, choice: Choice) {
    let owner = cx.clone();
    let cx = cx.clone();
    owner
        .spawn(async move {
            match sync.resolve(id, choice).await {
                Ok(report) => {
                    tell_report(&cx, &report);
                    bump(&cx);
                }
                Err(error) => cx.report(&error),
            }
        })
        .detach();
}

/// Sends local changes to the server in the background, so the edit shows at once.
pub(super) fn push_later(cx: &EngineCx, sync: PlaylistSync, id: PlaylistId) {
    let owner = cx.clone();
    let cx = cx.clone();
    owner
        .spawn(async move {
            match sync.push(id).await {
                Ok(report) => {
                    tell_report(&cx, &report);
                    if touched(&report) {
                        bump(&cx);
                    }
                }
                Err(error) => cx.report(&error),
            }
        })
        .detach();
}

/// Tells the user what a pull, push or resolve left for them.
fn tell_report(cx: &EngineCx, report: &SyncReport) {
    for _ in &report.conflicts {
        cx.notice(notice(NoticeLevel::Warning, "playlists.conflict"));
    }
    for _ in &report.dropped {
        cx.notice(notice(NoticeLevel::Warning, "playlists.sync-dropped"));
    }
    for (id, error) in &report.failed {
        tracing::debug!(playlist = id.0, code = ?error.code, "playlist sync failed: {}", error.message);
    }
    for key in &report.deferred {
        tracing::debug!(%key, "a server playlist waits for its songs to be scanned");
    }
}

/// Whether the report says anything happened to the lists on screen.
fn touched(report: &SyncReport) -> bool {
    !report.local_only.is_empty()
        || !report.conflicts.is_empty()
        || !report.failed.is_empty()
        || !report.deferred.is_empty()
        || !report.dropped.is_empty()
}

/// Lists and playlist contents are queried again after this.
pub(super) fn bump(cx: &EngineCx) {
    cx.slices.library.update(|slice| slice.revision += 1);
}

fn shared(cx: &EngineCx) -> Arc<State> {
    cx.state()
}

fn take_refusal(state: &State, candidate: &PendingAdd) -> bool {
    let mut refused = lock(&state.refused);
    let matched = refused.as_ref() == Some(candidate);
    *refused = None;
    matched
}

fn refuse(state: &State, candidate: PendingAdd) {
    *lock(&state.refused) = Some(candidate);
}

/// Also after a panic elsewhere: what this guards is whole at every moment.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

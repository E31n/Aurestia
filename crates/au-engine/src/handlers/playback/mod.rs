//! Playing, seeking, sound settings.
//!
//! One task owns the player, and with it the queue that plays: which song comes next, what the backend has loaded and
//! what the screens show would never fit together if two modules changed them. So [`queue`](super::queue) hands its
//! intents over as well.
//!
//! - `desk` is that task. It takes in everything that happens, lets the player think, publishes both slices and does
//!   what the player wants done.
//! - `player` is the player itself, a state machine that is only data.
//! - `find` goes from a song to something that can be played.
//!
//! Other modules reach it here: [`saved()`] and [`bring_back()`] for whoever keeps a queue while the app is closed or
//! while another one plays, [`look_again()`] for whoever changes what comes next.

mod desk;
mod duration;
mod find;
mod message;
mod player;
mod saved;
mod saver;

use au_contracts::engine::{PlayStatus, PlaybackIntent, QueueEntry, QueueIntent};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, VersionId};
use au_contracts::rt::TaskHandle;
use tokio::sync::oneshot;

use self::desk::Desk;
use self::message::Input;
pub use self::saved::Saved;
use super::queue::entries::Page;
use crate::spine::EngineCx;

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    desk::start(cx)
}

/// Ready as soon as the player knows about it. What it takes to carry it out, for example a slow server, keeps nobody
/// waiting.
pub(crate) async fn handle(cx: &EngineCx, intent: PlaybackIntent) -> Result<(), CoreError> {
    if matches!(intent, PlaybackIntent::Play)
        || (matches!(intent, PlaybackIntent::Toggle)
            && matches!(
                cx.slices.playback.get().status,
                PlayStatus::Paused | PlayStatus::Idle | PlayStatus::Failed
            ))
    {
        super::practice::resume(cx);
    }
    Desk::of(cx).send(Input::Playback(intent))
}

// ---- for `queue`

pub(crate) fn change_queue(cx: &EngineCx, intent: QueueIntent) -> Result<(), CoreError> {
    Desk::of(cx).send(Input::Queue(intent))
}

/// Wait for preceding queue edits, freeze the clock and start fading out. Only a switch calls this,
/// and it always follows with `bring_back`, even on a failed write.
pub(crate) async fn park(cx: &EngineCx) -> Result<bool, CoreError> {
    let (done, parked) = oneshot::channel();
    Desk::of(cx).send(Input::Park(done))?;
    parked
        .await
        .map_err(|_| CoreError::new(ErrorCode::Cancelled, "the player stopped"))
}

/// A part of the queue that plays, as it is now.
pub(crate) fn queue_page(cx: &EngineCx, offset: u32, limit: u32) -> Page {
    Desk::of(cx).look(|player| player.page(offset, limit))
}

/// Keep the current load and its clock while the library gives it a different identity.
pub(crate) fn reidentify(
    cx: &EngineCx,
    from: TrackId,
    to: QueueEntry,
    split: Option<VersionId>,
) -> Result<(), CoreError> {
    Desk::of(cx).send(Input::Reidentified { from, to, split })
}

// ---- for other modules

/// Everything that has to be there again after the app was closed (`session`), or when the user comes back to this
/// queue (`queues`). Also right after the player has stopped, which it does before those two.
///
/// The slices tell when it is worth saving: the order only when `QueueSlice::revision` has changed, the modes and
/// the current entry with every change of that slice, the position whenever.
pub fn saved(cx: &EngineCx) -> Saved {
    let now = cx.rt.mono_ms();
    Desk::of(cx).look(|player| player.saved(now))
}

/// Puts this in the place of the queue that plays. The song is not loaded before somebody wants to hear it, which is at
/// once when `plays` is true.
///
/// Ready when the screens show it. An app that starts up [holds](EngineCx::hold) them until then, so nobody ever sees
/// an empty queue. When the user was faster and something plays already, it is a `Conflict` and that goes on, unless
/// `plays` is true. The sound settings are taken over in any case.
pub async fn bring_back(cx: &EngineCx, saved: Saved, plays: bool) -> Result<(), CoreError> {
    let (done, shown) = oneshot::channel();
    let saved = Box::new(saved);
    Desk::of(cx).send(Input::BringBack { saved, plays, done })?;
    let overtaken = |_| Err(CoreError::new(ErrorCode::Cancelled, "something else came in between"));
    shown.await.unwrap_or_else(overtaken)
}

/// Goes on with what [`bring_back`] has brought, or only loads it when `plays` is false, so that the next press on play
/// is heard at once. Nothing happens when the user has done something in the meantime.
pub fn restored(cx: &EngineCx, play: u64, ms: u32, plays: bool) {
    let _ = Desk::of(cx).send(Input::Restored { play, ms, plays });
}

/// Apply an edited profile to whichever device is current when the player receives it.
pub(crate) fn refresh_sound(cx: &EngineCx) -> Result<(), CoreError> {
    Desk::of(cx).send(Input::RefreshSound)
}

/// Something has changed that decides what comes after the current song: `stop_after_current` or `sleep` in the
/// playback slice (`practice`), the network or the quality (`policy`), whether the music goes on by itself
/// (`discovery`), a cut-off end of a song. What was prepared is thrown away and prepared anew. The current song notices
/// nothing.
pub fn look_again(cx: &EngineCx) {
    if let Err(error) = Desk::of(cx).send(Input::LookAgain) {
        tracing::debug!("too late: {}", error.message);
    }
}

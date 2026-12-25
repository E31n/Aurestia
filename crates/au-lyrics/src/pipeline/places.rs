//! The ports a finder asks for lyrics that are already near the song.

use std::future::Future;
use std::task::{Context, Poll};

use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::lyrics::RawLyrics;
use au_contracts::model::Track;
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync};

/// Lyrics of one server for a song.
#[derive(Clone, Debug)]
pub struct ServerLyrics {
    pub source: SourceId,
    pub raw: Vec<RawLyrics>,
}

/// Embedded tags, sidecar files and the track's servers.
pub trait Places: MaybeSend + MaybeSync {
    fn embedded(&self, track: &Track) -> BoxFut<'_, Result<Vec<RawLyrics>, CoreError>>;
    fn sidecar(&self, track: &Track) -> BoxFut<'_, Result<Vec<RawLyrics>, CoreError>>;
    fn server(&self, track: &Track) -> BoxFut<'_, Result<Vec<ServerLyrics>, CoreError>>;
}

/// What one [`Finder::find`](super::Finder::find) needs besides the song and the finder itself.
pub struct FindCtx<'a> {
    pub places: &'a dyn Places,
    /// `true` when the song is not playing yet, so lrclib's background limits apply.
    pub background: bool,
}

/// Polls every future to the end, answering `None` for a slot that never finished (which the callers cannot get).
pub(super) async fn join_all<T>(futs: Vec<BoxFut<'_, T>>) -> Vec<Option<T>> {
    let mut slots: Vec<Option<T>> = futs.iter().map(|_| None).collect();
    let mut futs: Vec<Option<BoxFut<'_, T>>> = futs.into_iter().map(Some).collect();
    std::future::poll_fn(|cx: &mut Context<'_>| {
        let mut waiting = false;
        for (index, slot) in slots.iter_mut().enumerate() {
            if slot.is_some() {
                continue;
            }
            let Some(fut) = futs[index].as_mut() else {
                continue;
            };
            match fut.as_mut().poll(cx) {
                Poll::Ready(value) => {
                    *slot = Some(value);
                    futs[index] = None;
                }
                Poll::Pending => waiting = true,
            }
        }
        if waiting { Poll::Pending } else { Poll::Ready(()) }
    })
    .await;
    slots
}

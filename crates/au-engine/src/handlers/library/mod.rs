//! Likes, ratings, bookmarks, joining and splitting songs, and the lists that follow the library.

mod expand;
mod listen;
mod mutate;
mod portraits;

use std::sync::Arc;

use au_contracts::engine::{LibraryIntent, PlayTarget, QueueEntry};
use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::model::Track;
use au_contracts::rt::{BoxFut, TaskHandle};
use au_store::library::LibraryRepo;

use crate::spine::{EngineCx, Library};

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    if cx.db().is_err() {
        return None;
    }
    let hold = cx.hold();
    let events = cx.listen();
    listen::warm_search(cx);
    Some(cx.spawn(listen::run(cx.clone(), events, hold)))
}

/// All but `SetTrim`.
pub(crate) async fn handle(cx: &EngineCx, intent: LibraryIntent) -> Result<(), CoreError> {
    mutate::handle(cx, intent).await
}

/// Other songs can be seen now, without a scan.
pub(crate) async fn shown_again(cx: &EngineCx) {
    listen::refresh_counts(cx, true).await;
    listen::warm_search(cx);
}

/// What `EngineCx::library` gives to every other module. Asked for each time, so it should cost next to nothing.
pub(crate) fn songs(cx: &EngineCx) -> Arc<dyn Library> {
    Arc::new(Songs { cx: cx.clone() })
}

struct Songs {
    cx: EngineCx,
}

impl Library for Songs {
    fn available_tracks(&self, ids: Vec<TrackId>) -> BoxFut<'_, Result<Vec<Track>, CoreError>> {
        Box::pin(async move { LibraryRepo::new(self.cx.db()?.clone()).available_tracks(ids).await })
    }

    fn expand(&self, what: &PlayTarget) -> BoxFut<'_, Result<Vec<QueueEntry>, CoreError>> {
        let what = what.clone();
        Box::pin(async move { expand::expand(&self.cx, &what).await })
    }

    fn track(&self, id: TrackId) -> BoxFut<'_, Result<Track, CoreError>> {
        Box::pin(async move {
            let db = self.cx.db()?.clone();
            LibraryRepo::new(db).track(id).await
        })
    }
}

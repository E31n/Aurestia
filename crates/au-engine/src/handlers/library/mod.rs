//! Likes, ratings, bookmarks, joining and splitting songs.

use std::sync::Arc;

use au_contracts::engine::{LibraryIntent, PlayTarget, QueueEntry};
use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::model::Track;
use au_contracts::rt::{BoxFut, TaskHandle};

use crate::spine::{EngineCx, Library, unfilled};

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// All but `SetTrim`.
pub(crate) async fn handle(_cx: &EngineCx, _intent: LibraryIntent) -> Result<(), CoreError> {
    unfilled()
}

/// What `EngineCx::library` gives to every other module. Asked for each time, so it should cost next to nothing.
pub(crate) fn songs(_cx: &EngineCx) -> Arc<dyn Library> {
    Arc::new(Songs)
}

struct Songs;

impl Library for Songs {
    fn expand(&self, _what: &PlayTarget) -> BoxFut<'_, Result<Vec<QueueEntry>, CoreError>> {
        Box::pin(async { unfilled() })
    }

    fn track(&self, _id: TrackId) -> BoxFut<'_, Result<Track, CoreError>> {
        Box::pin(async { unfilled() })
    }
}

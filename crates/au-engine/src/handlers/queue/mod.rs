//! The queue that plays: its entries, and how the screens see them.
//!
//! It belongs to the player, which moves it from song to song. So the intents go to [`playback`](super::playback), and
//! the pages come from there.

pub(crate) mod entries;
pub(crate) mod songs;

use std::collections::BTreeMap;

use au_contracts::engine::{Query, QueryResult, QueueEntry, QueueIntent, QueueItem, QueuePage};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::TrackId;
use au_contracts::model::Track;
use au_contracts::rt::TaskHandle;

use super::playback;
use crate::spine::{EngineCx, unfilled};

/// As for every list.
const MOST_IN_A_PAGE: u32 = 500;

/// The task of `playback` looks after the queue as well.
pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

pub(crate) async fn handle(cx: &EngineCx, intent: QueueIntent) -> Result<(), CoreError> {
    playback::change_queue(cx, intent)
}

/// `Query::Queue`.
pub(crate) async fn answer(cx: &EngineCx, query: Query) -> Result<QueryResult, CoreError> {
    let Query::Queue { queue, offset, limit } = query else {
        return unfilled();
    };
    let page = playback::queue_page(cx, offset, limit.min(MOST_IN_A_PAGE));
    if queue.is_some_and(|queue| queue != page.queue) {
        // The player has only one. Once there are others, `queues` knows what is in them.
        return Err(CoreError::new(ErrorCode::NotFound, "this queue does not play"));
    }
    let ids = page.entries.iter().map(|(_, entry)| entry.track).collect();
    let songs: BTreeMap<TrackId, Option<Track>> = songs::read(cx, ids).await.into_iter().collect();
    let items = page.entries.iter().map(|(ordinal, entry)| {
        let song = songs.get(&entry.track).and_then(Option::as_ref);
        item(*ordinal, entry, song)
    });
    Ok(QueryResult::Queue(QueuePage {
        items: items.collect(),
        total: page.total,
        offset,
        revision: page.revision,
    }))
}

/// An entry as the screens show it. Without `song`, the library knows nothing about it any more.
pub(crate) fn item(ordinal: u32, entry: &QueueEntry, song: Option<&Track>) -> QueueItem {
    let artists = song.map(|song| song.artists.iter().map(|artist| artist.name.as_str()));
    QueueItem {
        ordinal,
        track: entry.track,
        title: song.map(|song| song.title.clone()).unwrap_or_default(),
        artist: artists
            .map(|names| names.collect::<Vec<_>>().join(", "))
            .unwrap_or_default(),
        cover: song.and_then(|song| song.cover),
        duration_ms: entry.duration_ms,
        origin: entry.origin,
    }
}

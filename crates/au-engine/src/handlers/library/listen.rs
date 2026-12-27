//! What the library keeps from events, and keeping the search list current.

use au_contracts::ids::{TrackId, UnixMs, VersionId};
use au_store::library::LibraryRepo;
use au_store::state::{PlayRecord, StateRepo};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::query;
use crate::spine::{EngineCx, Event, Hold};

pub(super) async fn run(cx: EngineCx, mut events: UnboundedReceiver<Event>, hold: Hold) {
    refresh_counts(&cx, false).await;
    drop(hold);
    while let Some(event) = events.recv().await {
        match event {
            Event::PlayEnded {
                track,
                version,
                started_at,
                heard_ms,
                completed,
                ..
            } => record_play(&cx, track, version, started_at, heard_ms, completed).await,
            Event::ScanFinished { source } => {
                refresh_counts(&cx, true).await;
                warm_search(&cx);
                super::portraits::after_scan(&cx, source);
            }
            Event::LengthLearned { version, duration_ms } => learn_length(&cx, version, duration_ms).await,
            Event::TrackAnalysed { .. } => refresh_counts(&cx, true).await,
            _ => {}
        }
    }
}

/// Fills the search list in a task of its own, so that nothing waits for it.
pub(super) fn warm_search(cx: &EngineCx) {
    let Ok(search) = query::search_repo(cx) else {
        return;
    };
    let owner = cx.clone();
    owner
        .spawn(async move {
            if let Err(error) = search.warm().await {
                tracing::warn!(%error, "the search list could not be built");
            }
        })
        .detach();
}

pub(super) async fn refresh_counts(cx: &EngineCx, bump: bool) {
    let Ok(db) = cx.db() else {
        return;
    };
    match LibraryRepo::new(db.clone()).counts().await {
        Ok(counts) => cx.slices.library.update(|slice| {
            slice.tracks = counts.tracks;
            slice.albums = counts.albums;
            slice.artists = counts.artists;
            slice.total_ms = counts.total_ms;
            slice.analysed = counts.analysed;
            if bump {
                slice.revision += 1;
            }
        }),
        Err(error) => tracing::warn!(%error, "the library counts could not be read"),
    }
}

async fn learn_length(cx: &EngineCx, version: VersionId, duration_ms: u32) {
    let Ok(db) = cx.db() else {
        return;
    };
    match LibraryRepo::new(db.clone()).learn_length(version, duration_ms).await {
        Ok(true) => refresh_counts(cx, true).await,
        Ok(false) => {}
        Err(error) => tracing::warn!(code = ?error.code, "the length of a song was not stored"),
    }
}

async fn record_play(
    cx: &EngineCx,
    track: TrackId,
    version: VersionId,
    started_at: UnixMs,
    heard_ms: u32,
    completed: bool,
) {
    let Ok(db) = cx.db() else {
        return;
    };
    let db = db.clone();
    let library = LibraryRepo::new(db.clone());
    let source = match library.track(track).await {
        Ok(track) => track
            .versions
            .into_iter()
            .find(|stored| stored.id == version)
            .map(|stored| stored.source),
        Err(_) => None,
    };
    let play = PlayRecord {
        track,
        source,
        started_at,
        played_ms: heard_ms,
        completed,
        device: cx.platform.device_name(),
    };
    match StateRepo::new(db).record_play(play).await {
        Ok(()) => {
            cx.slices.library.update(|slice| slice.revision += 1);
            if let Ok(search) = query::search_repo(cx)
                && let Err(error) = search.reindex(vec![track]).await
            {
                tracing::warn!(%error, "the search list could not keep up with a play");
            }
        }
        Err(error) => tracing::warn!(code = ?error.code, "a finished play was not stored"),
    }
}

//! Changing what the user did with songs, and carrying the player and the lists along.

use std::collections::BTreeSet;

use au_contracts::engine::{LibraryIntent, PlayTarget, QueueEntry, TrackFilter, TrackSort};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, VersionId};
use au_contracts::library::StateField;
use au_store::library::LibraryRepo;
use au_store::state::StateRepo;

use super::expand;
use super::listen::refresh_counts;
use crate::query;
use crate::spine::{EngineCx, unfilled};

pub(super) async fn handle(cx: &EngineCx, intent: LibraryIntent) -> Result<(), CoreError> {
    match intent {
        LibraryIntent::SetLiked { what, on } => set_field(cx, &what, StateField::Liked { on }).await,
        LibraryIntent::SetRating { what, rating } => {
            if let Some(stars) = rating
                && !(1..=5).contains(&stars)
            {
                return Err(CoreError::new(ErrorCode::InvalidInput, "a rating is from 1 to 5 stars"));
            }
            set_field(cx, &what, StateField::Rating { stars: rating }).await
        }
        LibraryIntent::AddBookmark {
            track,
            start_ms,
            end_ms,
            label,
            note,
        } => {
            let db = cx.db()?.clone();
            StateRepo::new(db)
                .add_bookmark(track, start_ms, end_ms, label, note, cx.rt.unix_ms())
                .await
                .map(|_| ())
        }
        LibraryIntent::EditBookmark { id, label, note } => {
            let db = cx.db()?.clone();
            StateRepo::new(db).edit_bookmark(id, label, note).await
        }
        LibraryIntent::RemoveBookmark { id } => {
            let db = cx.db()?.clone();
            StateRepo::new(db).remove_bookmark(id).await
        }
        LibraryIntent::SplitVersion { version } => split_version(cx, version).await,
        LibraryIntent::MergeTracks { keep, merge } => merge_tracks(cx, keep, merge).await,
        LibraryIntent::SetTrim { .. } => unfilled(),
        _ => unfilled(),
    }
}

async fn set_field(cx: &EngineCx, what: &PlayTarget, field: StateField) -> Result<(), CoreError> {
    let entries = expand::expand(cx, what).await?;
    let tracks = unique_tracks(&entries);
    if tracks.is_empty() {
        return Ok(());
    }
    let db = cx.db()?.clone();
    let state = StateRepo::new(db.clone());
    let now = cx.rt.unix_ms();
    let mut retries = 0u8;
    loop {
        let mut out = Vec::new();
        if let Some(hook) = &cx.hooks.likes {
            for &track in &tracks {
                out.extend(hook.outgoing(track, field).await?);
            }
        }
        match state.set_state(tracks.clone(), field, out, now).await {
            Ok(()) => break,
            Err(error) if error.code == ErrorCode::Conflict && retries < 3 => retries += 1,
            Err(error) => return Err(error),
        }
    }
    let slice = cx.slices.playback.get();
    let playing = slice.track.as_ref().map(|track| track.id);
    let fresh = match playing.filter(|id| tracks.contains(id)) {
        Some(id) => LibraryRepo::new(db).track(id).await.ok(),
        None => None,
    };
    cx.slices.library.update(|slice| slice.revision += 1);
    if let Some(fresh) = fresh {
        cx.slices.playback.update(|playback| {
            if playback.track.as_ref().is_some_and(|track| track.id == fresh.id) {
                playback.track = Some(fresh);
            }
        });
    }
    if matches!(field, StateField::Liked { .. })
        && let Ok(search) = query::search_repo(cx)
        && let Err(error) = search.reindex(tracks).await
    {
        tracing::warn!(%error, "the search list could not keep up with a like");
    }
    Ok(())
}

fn unique_tracks(entries: &[QueueEntry]) -> Vec<TrackId> {
    let mut seen = BTreeSet::new();
    let mut tracks = Vec::new();
    for entry in entries {
        if seen.insert(entry.track) {
            tracks.push(entry.track);
        }
    }
    tracks
}

async fn split_version(cx: &EngineCx, version: VersionId) -> Result<(), CoreError> {
    let db = cx.db()?.clone();
    let library = LibraryRepo::new(db);
    let before = cx.slices.playback.get();
    let mut old_id = before
        .track
        .as_ref()
        .filter(|track| track.versions.iter().any(|stored| stored.id == version))
        .map(|track| track.id);
    if old_id.is_none() {
        old_id = track_of_version(&library, version).await?;
    }
    let new_id = library.split(version).await?;
    refresh_counts(cx, true).await;
    let after = cx.slices.playback.get();
    if after.version == Some(version)
        && let Ok(fresh) = library.track(new_id).await
    {
        cx.slices.playback.update(|playback| {
            if playback.version == Some(version) {
                playback.track = Some(fresh);
            }
        });
    } else if let Some(old_id) = old_id
        && after.track.as_ref().is_some_and(|track| track.id == old_id)
        && let Ok(fresh) = library.track(old_id).await
    {
        cx.slices.playback.update(|playback| {
            if playback.track.as_ref().is_some_and(|track| track.id == old_id) {
                playback.track = Some(fresh);
            }
        });
    }
    if let Ok(search) = query::search_repo(cx) {
        let mut ids = vec![new_id];
        if let Some(old_id) = old_id
            && old_id != new_id
        {
            ids.push(old_id);
        }
        if let Err(error) = search.reindex(ids).await {
            tracing::warn!(%error, "the search list could not keep up with a split");
        }
    }
    Ok(())
}

/// The store has no direct lookup from a version to its song, so find it among the visible songs.
async fn track_of_version(library: &LibraryRepo, version: VersionId) -> Result<Option<TrackId>, CoreError> {
    let mut offset = 0u32;
    loop {
        let page = library
            .tracks(TrackFilter::All, TrackSort::default(), offset, 500)
            .await?;
        let total = page.total;
        let count = u32::try_from(page.items.len()).unwrap_or(u32::MAX);
        if let Some(track) = page
            .items
            .into_iter()
            .find(|track| track.versions.iter().any(|stored| stored.id == version))
        {
            return Ok(Some(track.id));
        }
        offset = offset.saturating_add(count);
        if count == 0 || offset >= total {
            return Ok(None);
        }
    }
}

async fn merge_tracks(cx: &EngineCx, keep: TrackId, merge: TrackId) -> Result<(), CoreError> {
    let db = cx.db()?.clone();
    let library = LibraryRepo::new(db);
    library.join(keep, merge).await?;
    refresh_counts(cx, true).await;
    let slice = cx.slices.playback.get();
    let follows = slice
        .track
        .as_ref()
        .is_some_and(|track| track.id == keep || track.id == merge);
    if follows
        && let Ok(fresh) = library.track(keep).await
    {
        cx.slices.playback.update(|playback| {
            if playback
                .track
                .as_ref()
                .is_some_and(|track| track.id == keep || track.id == merge)
            {
                playback.track = Some(fresh);
            }
        });
    }
    if let Ok(search) = query::search_repo(cx)
        && let Err(error) = search.reindex(vec![keep, merge]).await
    {
        tracing::warn!(%error, "the search list could not keep up with a merge");
    }
    Ok(())
}

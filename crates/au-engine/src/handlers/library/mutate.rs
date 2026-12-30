//! Changing what the user did with songs, and carrying the player and the lists along.

use std::collections::BTreeSet;

use au_contracts::engine::{LibraryIntent, PlayTarget, QueueEntry};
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
    let changes_bookmarks = matches!(
        &intent,
        LibraryIntent::AddBookmark { .. } | LibraryIntent::EditBookmark { .. } | LibraryIntent::RemoveBookmark { .. }
    );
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
    }?;
    // Consumers must see the committed row, not the state before the asynchronous write.
    if changes_bookmarks {
        cx.slices.library.update(|slice| slice.revision += 1);
    }
    Ok(())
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
    let save = async {
        let mut retries = 0u8;
        loop {
            let mut out = Vec::new();
            if let Some(hook) = &cx.hooks.likes {
                for &track in &tracks {
                    out.extend(hook.outgoing(track, field).await?);
                }
            }
            match state.set_state(tracks.clone(), field, out, now).await {
                Ok(()) => return Ok(()),
                Err(error) if error.code == ErrorCode::Conflict && retries < 3 => retries += 1,
                Err(error) => return Err(error),
            }
        }
    };
    match &cx.hooks.likes {
        Some(hook) => hook.change(Box::pin(save)).await?,
        None => save.await?,
    }
    // The player already watches this revision and refreshes both slices together.
    cx.slices.library.update(|slice| slice.revision += 1);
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
    let library = LibraryRepo::new(cx.db()?.clone());
    let (old, new) = library.split_with_origin(version).await?;
    changed_identity(cx, &library, old, new, Some(version)).await
}

async fn merge_tracks(cx: &EngineCx, keep: TrackId, merge: TrackId) -> Result<(), CoreError> {
    let library = LibraryRepo::new(cx.db()?.clone());
    library.join(keep, merge).await?;
    changed_identity(cx, &library, merge, keep, None).await
}

async fn changed_identity(
    cx: &EngineCx,
    library: &LibraryRepo,
    from: TrackId,
    to: TrackId,
    split: Option<VersionId>,
) -> Result<(), CoreError> {
    let track = library.track(to).await?;
    crate::handlers::playback::reidentify(cx, from, expand::entry(&track), split)?;
    if let Ok(search) = query::search_repo(cx)
        && let Err(error) = search.reindex(vec![from, to]).await
    {
        tracing::warn!(%error, "the search list could not keep up with a changed song");
    }
    refresh_counts(cx, true).await;
    Ok(())
}

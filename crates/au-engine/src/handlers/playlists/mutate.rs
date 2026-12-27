//! Local edits, copying a read-only server playlist before changing it.

use std::collections::BTreeSet;

use au_contracts::engine::{Intent, Notice, NoticeLevel, PlayTarget, PlaylistCover, PlaylistIntent, Spot};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{PlaylistId, SourceId, TrackId, UnixMs};
use au_contracts::model::{Playlist, SyncState};
use au_contracts::provider::{Capabilities, PlaylistWrite, Providers};
use au_library::playlist_sync::PlaylistSync;
use au_store::playlists::{NewPlaylist, PlaylistItem, PlaylistRepo};

use super::{PendingAdd, bump, push_later, refuse, shared, syncer, take_refusal};
use crate::spine::{EngineCx, notice, unfilled};

pub(super) async fn handle(cx: &EngineCx, intent: PlaylistIntent) -> Result<(), CoreError> {
    let sync = syncer(cx)?;
    match intent {
        PlaylistIntent::Create { name, what, source } => create(cx, &sync, name, what, source).await,
        PlaylistIntent::Rename { id, name } => rename(cx, &sync, id, name).await,
        PlaylistIntent::SetCover { id, choice } => set_cover(cx, &sync, id, choice).await,
        PlaylistIntent::Delete { id } => delete(cx, &sync, id).await,
        PlaylistIntent::Add { id, what } => add(cx, &sync, id, what).await,
        PlaylistIntent::Remove { id, spots } => remove(cx, &sync, id, spots).await,
        PlaylistIntent::Move { id, from, to } => move_from(cx, &sync, id, from, to).await,
        _ => unfilled(),
    }
}

fn repo(cx: &EngineCx) -> Result<PlaylistRepo, CoreError> {
    Ok(PlaylistRepo::new(cx.db()?.clone()))
}

pub(in crate::handlers) fn checked_name(name: String) -> Result<String, CoreError> {
    if name.trim().is_empty() {
        return Err(CoreError::new(ErrorCode::InvalidInput, "a playlist needs a name"));
    }
    Ok(name)
}

async fn find_list(repo: &PlaylistRepo, id: PlaylistId) -> Result<Playlist, CoreError> {
    repo.list()
        .await?
        .into_iter()
        .find(|playlist| playlist.id == id)
        .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "playlist no longer exists"))
}

async fn tracks_of(cx: &EngineCx, what: &PlayTarget) -> Result<Vec<TrackId>, CoreError> {
    let library = cx.library();
    let entries = library.expand(what).await?;
    Ok(entries.into_iter().map(|entry| entry.track).collect())
}

fn ensure_writable_source(cx: &EngineCx, source: SourceId) -> Result<(), CoreError> {
    let provider = cx
        .providers
        .get(source)
        .ok_or_else(|| CoreError::new(ErrorCode::Offline, "playlist source is unavailable").from_source(source))?;
    if !provider.capabilities().contains(Capabilities::PLAYLISTS_WRITE) {
        return Err(
            CoreError::new(ErrorCode::PermissionDenied, "this source cannot store playlists").from_source(source),
        );
    }
    Ok(())
}

/// Gives back the playlist to change: the same one, or a local copy when it is read-only.
async fn editable(
    sync: &PlaylistSync,
    repo: &PlaylistRepo,
    id: PlaylistId,
    now: UnixMs,
) -> Result<(PlaylistId, bool), CoreError> {
    if sync.writable(id).await? {
        return Ok((id, false));
    }
    let list = find_list(repo, id).await?;
    let tracks: Vec<TrackId> = repo.all_items(id).await?.into_iter().map(|item| item.track).collect();
    let copy = repo.create(NewPlaylist::manual(list.name), now).await?;
    repo.replace_items(copy, &tracks, now).await?;
    tracing::info!(
        playlist = id.0,
        copy = copy.0,
        "a read-only playlist was copied for editing"
    );
    Ok((copy, true))
}

/// What every edit finishes with: a word when a copy was made, the lists to read again, and the push.
async fn finished(
    cx: &EngineCx,
    sync: &PlaylistSync,
    repo: &PlaylistRepo,
    target: PlaylistId,
    changed: bool,
    copied: bool,
) -> Result<(), CoreError> {
    if copied {
        cx.notice(notice(NoticeLevel::Info, "playlists.copied"));
    }
    if !changed {
        return Ok(());
    }
    bump(cx);
    if repo.sync_info(target).await?.source.is_some() {
        push_later(cx, sync.clone(), target);
    }
    Ok(())
}

async fn create(
    cx: &EngineCx,
    sync: &PlaylistSync,
    name: String,
    what: Option<PlayTarget>,
    source: Option<SourceId>,
) -> Result<(), CoreError> {
    let name = checked_name(name)?;
    let tracks = match &what {
        Some(what) => tracks_of(cx, what).await?,
        None => Vec::new(),
    };
    if let Some(source) = source {
        ensure_writable_source(cx, source)?;
    }
    let repo = repo(cx)?;
    let now = cx.rt.unix_ms();
    let id = {
        let _edit = sync.edit().await;
        let mut new = NewPlaylist::manual(name);
        new.source = source;
        new.sync = if source.is_some() {
            SyncState::Pending
        } else {
            SyncState::LocalOnly
        };
        let id = repo.create(new, now).await?;
        if !tracks.is_empty() {
            repo.replace_items(id, &tracks, now).await?;
        }
        id
    };
    bump(cx);
    if source.is_some() {
        push_later(cx, sync.clone(), id);
    }
    Ok(())
}

async fn rename(cx: &EngineCx, sync: &PlaylistSync, id: PlaylistId, name: String) -> Result<(), CoreError> {
    let name = checked_name(name)?;
    let repo = repo(cx)?;
    let now = cx.rt.unix_ms();
    let (target, copied) = {
        let _edit = sync.edit().await;
        let list = find_list(&repo, id).await?;
        if list.name == name {
            return Ok(());
        }
        let (target, copied) = editable(sync, &repo, id, now).await?;
        repo.rename(target, &name, now).await?;
        (target, copied)
    };
    finished(cx, sync, &repo, target, true, copied).await
}

async fn set_cover(cx: &EngineCx, sync: &PlaylistSync, id: PlaylistId, choice: PlaylistCover) -> Result<(), CoreError> {
    let (first_only, jpeg) = match choice {
        PlaylistCover::Automatic => (false, None),
        PlaylistCover::First => (true, None),
        PlaylistCover::File { path } => {
            let bytes = cx.platform.read_chosen(&path, 16 << 20).await?;
            (false, Some(au_net::images::imported_cover(&bytes)?))
        }
        _ => return unfilled(),
    };
    // Never hold the sync lock across the file read or image decoding.
    let _edit = sync.edit().await;
    if !sync.writable(id).await? {
        return Err(CoreError::new(
            ErrorCode::PermissionDenied,
            "this playlist is read-only",
        ));
    }
    repo(cx)?.set_artwork(id, first_only, jpeg, cx.rt.unix_ms()).await?;
    bump(cx);
    Ok(())
}

async fn delete(cx: &EngineCx, sync: &PlaylistSync, id: PlaylistId) -> Result<(), CoreError> {
    let repo = repo(cx)?;
    let info = repo.sync_info(id).await?;
    // Removing an unsynced mix is local, even if it began as a server list.
    // Check membership too: deletion can race the first background sync.
    if let Some(source) = info.source
        && !repo.needs_other_server(id, source).await?
        && find_list(&repo, id).await?.sync != SyncState::LocalOnly
    {
        if !sync.writable(id).await? {
            return Err(CoreError::new(
                ErrorCode::PermissionDenied,
                "a read-only server playlist cannot be deleted",
            )
            .from_source(source));
        }
        if let Some(key) = info.remote_key.as_deref() {
            let provider = cx.providers.get(source).ok_or_else(|| {
                CoreError::new(ErrorCode::Offline, "playlist source is unavailable").from_source(source)
            })?;
            let op = PlaylistWrite::Delete {
                key: key.to_owned(),
                base: info.remote_rev.clone(),
            };
            match provider.write_playlist(&op).await {
                Ok(_) => {}
                Err(error) if error.code == ErrorCode::NotFound => {}
                Err(error) => return Err(error),
            }
        }
    }
    {
        let _edit = sync.edit().await;
        repo.delete(id).await?;
    }
    bump(cx);
    Ok(())
}

async fn add(cx: &EngineCx, sync: &PlaylistSync, id: PlaylistId, what: PlayTarget) -> Result<(), CoreError> {
    let tracks = tracks_of(cx, &what).await?;
    let repo = repo(cx)?;
    let now = cx.rt.unix_ms();
    let state = shared(cx);
    let mut asked = false;
    let mut target = id;
    let mut copied = false;
    {
        let _edit = sync.edit().await;
        let existing: BTreeSet<TrackId> = repo.all_items(id).await?.into_iter().map(|item| item.track).collect();
        let candidate = PendingAdd {
            id,
            tracks: tracks.clone(),
        };
        let refused_before = take_refusal(&state, &candidate);
        let duplicate = tracks.iter().any(|track| existing.contains(track));
        if duplicate && !refused_before {
            refuse(&state, candidate);
            asked = true;
        } else if !tracks.is_empty() {
            let (chosen, was_copied) = editable(sync, &repo, id, now).await?;
            repo.insert_many_at(chosen, u32::MAX, &tracks, now).await?;
            target = chosen;
            copied = was_copied;
        }
    }
    if asked {
        cx.notice(duplicate_notice(id, what));
        return Ok(());
    }
    finished(cx, sync, &repo, target, !tracks.is_empty(), copied).await
}

fn duplicate_notice(id: PlaylistId, what: PlayTarget) -> Notice {
    let mut told = notice(NoticeLevel::Info, "playlists.duplicate");
    told.action = Some(Intent::Playlist(PlaylistIntent::Add { id, what }));
    told
}

async fn remove(cx: &EngineCx, sync: &PlaylistSync, id: PlaylistId, spots: Vec<Spot>) -> Result<(), CoreError> {
    let repo = repo(cx)?;
    let now = cx.rt.unix_ms();
    let (target, copied, changed) = {
        let _edit = sync.edit().await;
        let current = repo.items(id, 0, u32::MAX).await?;
        if !spots.iter().any(|spot| nearest_rank(&current.items, *spot).is_some()) {
            return Ok(());
        }
        let (target, copied) = editable(sync, &repo, id, now).await?;
        let page = if copied {
            repo.items(target, 0, u32::MAX).await?
        } else {
            current
        };
        let mut ranks = BTreeSet::new();
        for spot in spots {
            if let Some(rank) = nearest_rank(&page.items, spot) {
                ranks.insert(rank);
            }
        }
        let changed = !ranks.is_empty();
        if changed {
            let ranks: Vec<String> = ranks.into_iter().collect();
            repo.remove(target, &ranks, now).await?;
        }
        (target, copied, changed)
    };
    finished(cx, sync, &repo, target, changed || copied, copied).await
}

async fn move_from(cx: &EngineCx, sync: &PlaylistSync, id: PlaylistId, from: Spot, to: u32) -> Result<(), CoreError> {
    let repo = repo(cx)?;
    let now = cx.rt.unix_ms();
    let (target, copied, changed) = {
        let _edit = sync.edit().await;
        let current = repo.items(id, 0, u32::MAX).await?;
        let Some(position) = spot_position(&current.items, from) else {
            return Ok(());
        };
        let last = u32::try_from(current.items.len().saturating_sub(1)).unwrap_or(u32::MAX);
        if usize::try_from(to.min(last)).unwrap_or(usize::MAX) == position {
            return Ok(());
        }
        let (target, copied) = editable(sync, &repo, id, now).await?;
        let page = if copied {
            repo.items(target, 0, u32::MAX).await?
        } else {
            current
        };
        if let Some(position) = spot_position(&page.items, from) {
            let rank = page.items[position].rank.clone();
            repo.move_item(target, &rank, to, now).await?;
            (target, copied, true)
        } else {
            (target, copied, false)
        }
    };
    finished(cx, sync, &repo, target, changed || copied, copied).await
}

fn spot_position(items: &[PlaylistItem], spot: Spot) -> Option<usize> {
    let wanted = usize::try_from(spot.index).unwrap_or(usize::MAX);
    if items.get(wanted).is_some_and(|item| item.track == spot.track) {
        return Some(wanted);
    }
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.track == spot.track)
        .min_by_key(|&(index, _)| (index.abs_diff(wanted), index))
        .map(|(index, _)| index)
}

fn nearest_rank(items: &[PlaylistItem], spot: Spot) -> Option<String> {
    spot_position(items, spot).map(|index| items[index].rank.clone())
}

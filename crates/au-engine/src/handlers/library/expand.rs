//! Turning a `PlayTarget` into the songs it names, storing live results on the way.

use std::collections::BTreeSet;

use au_contracts::engine::{FolderPage, ItemOrigin, PlayTarget, QueueEntry, TrackFilter, TrackSort, TrackSortKey};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{ArtistId, PlaylistId, SourceId, TrackId};
use au_contracts::library::KeyedTrack;
use au_contracts::model::{Album, Track};
use au_contracts::provider::RemoteTrack;
use au_library::matching::key_track;
use au_store::library::LibraryRepo;
use au_store::playlists::PlaylistRepo;

use crate::query;
use crate::spine::EngineCx;

pub(super) async fn expand(cx: &EngineCx, what: &PlayTarget) -> Result<Vec<QueueEntry>, CoreError> {
    let db = cx.db()?.clone();
    let library = LibraryRepo::new(db.clone());
    match what {
        PlayTarget::Tracks(ids) => Ok(entries_of(tracks_in_order(&library, ids).await?)),
        PlayTarget::Album(id) => {
            let detail = library.album(*id).await?;
            let tracks: Vec<Track> = detail.discs.into_iter().flatten().collect();
            Ok(entries_of(tracks))
        }
        PlayTarget::Artist(id) => Ok(entries_of(artist_tracks(&library, *id).await?)),
        PlayTarget::Playlist(id) => {
            let playlists = PlaylistRepo::new(db);
            Ok(entries_of(playlist_tracks(&library, &playlists, *id).await?))
        }
        PlayTarget::Folder { source, path } => Ok(entries_of(folder_tracks(&library, *source, path).await?)),
        PlayTarget::Liked => Ok(entries_of(liked_tracks(&library).await?)),
        PlayTarget::Mix(kind) => {
            let ids = cx.mix(*kind).await?;
            Ok(entries_of(tracks_in_order(&library, &ids).await?))
        }
        PlayTarget::List { filter, sort } => Ok(entries_of(list_tracks(cx, &library, filter, *sort).await?)),
        PlayTarget::Remote { source, items } => remote_entries(cx, *source, items).await,
        _ => Err(CoreError::new(
            ErrorCode::Unsupported,
            "this target cannot be expanded yet",
        )),
    }
}

fn entries_of(tracks: Vec<Track>) -> Vec<QueueEntry> {
    tracks
        .into_iter()
        .map(|track| {
            let id = track.id;
            let album = track.album.as_ref().map(|album| album.id);
            let artist = track.artists.first().map(|artist| artist.id);
            let duration_ms = track.duration_ms;
            let rating = track.state.rating;
            let last_played_at = track.state.last_played_at;
            QueueEntry {
                track: id,
                album,
                artist,
                duration_ms,
                origin: ItemOrigin::Context,
                rating,
                last_played_at,
            }
        })
        .collect()
}

async fn tracks_in_order(library: &LibraryRepo, ids: &[TrackId]) -> Result<Vec<Track>, CoreError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    match library.tracks_by_ids(ids.to_vec()).await {
        Ok(tracks) => Ok(tracks),
        Err(error) if error.code == ErrorCode::NotFound => {
            let mut out = Vec::with_capacity(ids.len());
            for &id in ids {
                match library.track(id).await {
                    Ok(track) => out.push(track),
                    Err(error) if error.code == ErrorCode::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
            Ok(out)
        }
        Err(error) => Err(error),
    }
}

async fn artist_tracks(library: &LibraryRepo, id: ArtistId) -> Result<Vec<Track>, CoreError> {
    let detail = library.artist(id).await?;
    let mut albums: Vec<Album> = detail.albums;
    albums.extend(detail.appears_on);
    let mut seen = BTreeSet::new();
    albums.retain(|album| seen.insert(album.id));
    albums.sort_by(|a, b| {
        (a.year.is_none(), a.year.unwrap_or(0), a.title.as_str(), a.id.0).cmp(&(
            b.year.is_none(),
            b.year.unwrap_or(0),
            b.title.as_str(),
            b.id.0,
        ))
    });
    let mut tracks = Vec::new();
    let mut played = BTreeSet::new();
    for album in albums {
        match library.album(album.id).await {
            Ok(detail) => {
                for track in detail.discs.into_iter().flatten() {
                    if played.insert(track.id) {
                        tracks.push(track);
                    }
                }
            }
            Err(error) if error.code == ErrorCode::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(tracks)
}

async fn playlist_tracks(
    library: &LibraryRepo,
    playlists: &PlaylistRepo,
    id: PlaylistId,
) -> Result<Vec<Track>, CoreError> {
    let mut ids = Vec::new();
    let mut offset = 0u32;
    loop {
        let page = playlists.items(id, offset, 500).await?;
        let total = page.total;
        let count = u32::try_from(page.items.len()).unwrap_or(u32::MAX);
        ids.extend(page.items.into_iter().map(|item| item.track));
        offset = offset.saturating_add(count);
        if count == 0 || offset >= total {
            break;
        }
    }
    tracks_in_order(library, &ids).await
}

async fn folder_tracks(library: &LibraryRepo, source: SourceId, path: &str) -> Result<Vec<Track>, CoreError> {
    let mut tracks = Vec::new();
    let mut stack = vec![path.to_owned()];
    while let Some(current) = stack.pop() {
        let first = library.folder(source, current.clone(), 0, 500).await?;
        let FolderPage {
            folders,
            tracks: mut page,
            ..
        } = first;
        for folder in folders.into_iter().rev() {
            stack.push(folder.path);
        }
        loop {
            let offset = page.offset;
            let total = page.total;
            let count = u32::try_from(page.items.len()).unwrap_or(u32::MAX);
            let items = std::mem::take(&mut page.items);
            tracks.extend(items);
            let next = offset.saturating_add(count);
            if count == 0 || next >= total {
                break;
            }
            page = library.folder(source, current.clone(), next, 500).await?.tracks;
        }
    }
    Ok(tracks)
}

async fn liked_tracks(library: &LibraryRepo) -> Result<Vec<Track>, CoreError> {
    let sort = TrackSort {
        by: TrackSortKey::Added,
        descending: true,
    };
    let mut tracks = Vec::new();
    let mut offset = 0u32;
    loop {
        let page = library.tracks(TrackFilter::Liked, sort, offset, 500).await?;
        let total = page.total;
        let count = u32::try_from(page.items.len()).unwrap_or(u32::MAX);
        tracks.extend(page.items);
        offset = offset.saturating_add(count);
        if count == 0 || offset >= total {
            break;
        }
    }
    Ok(tracks)
}

async fn list_tracks(
    cx: &EngineCx,
    library: &LibraryRepo,
    filter: &TrackFilter,
    sort: TrackSort,
) -> Result<Vec<Track>, CoreError> {
    if let TrackFilter::Rules(rules) = filter {
        let ids = cx.matching(rules, sort).await?;
        return tracks_in_order(library, &ids).await;
    }
    let mut tracks = Vec::new();
    let mut offset = 0u32;
    loop {
        let page = library.tracks(filter.clone(), sort, offset, 500).await?;
        let total = page.total;
        let count = u32::try_from(page.items.len()).unwrap_or(u32::MAX);
        tracks.extend(page.items);
        offset = offset.saturating_add(count);
        if count == 0 || offset >= total {
            break;
        }
    }
    Ok(tracks)
}

async fn remote_entries(cx: &EngineCx, source: SourceId, items: &[RemoteTrack]) -> Result<Vec<QueueEntry>, CoreError> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let db = cx.db()?.clone();
    let library = LibraryRepo::new(db);
    let readings = cx.hooks.reading.as_deref();
    let keyed: Vec<KeyedTrack> = items.iter().map(|item| key_track(source, item, readings)).collect();
    let keys: Vec<String> = keyed.iter().map(|item| item.key.clone()).collect();
    let stats = library.upsert(source, keyed).await?;
    let mut tracks = Vec::with_capacity(items.len());
    for (item, key) in items.iter().zip(keys.iter()) {
        tracks.push(find_remote(&library, source, item, key).await?);
    }
    if stats.new_tracks > 0 || stats.new_versions > 0 || stats.updated > 0 {
        let ids: Vec<TrackId> = tracks.iter().map(|track| track.id).collect();
        if let Ok(search) = query::search_repo(cx)
            && let Err(error) = search.reindex(ids).await
        {
            tracing::warn!(%error, "the search list could not keep up with stored live results");
        }
        super::listen::refresh_counts(cx, true).await;
    }
    Ok(entries_of(tracks))
}

async fn find_remote(
    library: &LibraryRepo,
    source: SourceId,
    item: &RemoteTrack,
    key: &str,
) -> Result<Track, CoreError> {
    if let Some(track) = library.find_by_match_key(key).await?
        && track
            .versions
            .iter()
            .any(|version| version.source == source && version.item == item.item)
    {
        return Ok(track);
    }
    let mut offset = 0u32;
    loop {
        let page = library
            .tracks(TrackFilter::Source(source), TrackSort::default(), offset, 500)
            .await?;
        let total = page.total;
        let count = u32::try_from(page.items.len()).unwrap_or(u32::MAX);
        if let Some(track) = page.items.into_iter().find(|track| {
            track
                .versions
                .iter()
                .any(|version| version.source == source && version.item == item.item)
        }) {
            return Ok(track);
        }
        offset = offset.saturating_add(count);
        if count == 0 || offset >= total {
            break;
        }
    }
    Err(CoreError::new(
        ErrorCode::NotFound,
        "the stored song could not be found",
    ))
}

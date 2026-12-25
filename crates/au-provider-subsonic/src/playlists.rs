//! Playlists on the server.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::provider::{PlaylistWrite, RemotePlaylist};

use crate::SubsonicProvider;
use crate::model::Playlist;

pub(crate) async fn playlists(provider: &SubsonicProvider) -> Result<Vec<RemotePlaylist>, CoreError> {
    provider.ensure_extensions().await;
    let reply = provider.call_json("getPlaylists", &[]).await?;
    let summaries = reply.playlists.map(|list| list.playlist).unwrap_or_default();
    let mut out = Vec::with_capacity(summaries.len());
    for summary in summaries {
        let key = summary.id.trim();
        if key.is_empty() {
            continue;
        }
        let detail_reply = provider.call_json("getPlaylist", &[("id", key)]).await?;
        let detail = detail_reply
            .playlist
            .ok_or_else(|| corrupt(provider, "the server did not send the playlist"))?;
        for song in &detail.entry {
            provider.remember_song(song);
        }
        out.push(map_playlist(&detail, &summary));
    }
    Ok(out)
}

pub(crate) async fn write_playlist(
    provider: &SubsonicProvider,
    change: &PlaylistWrite,
) -> Result<RemotePlaylist, CoreError> {
    provider.ensure_extensions().await;
    match change {
        PlaylistWrite::Create { name, items } => create(provider, name, items).await,
        PlaylistWrite::Replace { key, items, base } => replace(provider, key, items, base.as_deref()).await,
        PlaylistWrite::Rename { key, name, base } => rename(provider, key, name, base.as_deref()).await,
        PlaylistWrite::Delete { key, base } => delete(provider, key, base.as_deref()).await,
        _ => Err(CoreError::new(ErrorCode::Unsupported, "this source cannot do that").from_source(provider.id)),
    }
}

async fn create(provider: &SubsonicProvider, name: &str, items: &[String]) -> Result<RemotePlaylist, CoreError> {
    let mut params = Vec::with_capacity(items.len() + 1);
    params.push(("name".to_owned(), name.to_owned()));
    for item in items {
        params.push(("songId".to_owned(), item.clone()));
    }
    let reply = provider.api_json_owned("createPlaylist", params).await?;
    let key = match reply.playlist {
        Some(playlist) if !playlist.id.trim().is_empty() => playlist.id,
        _ => find_created(provider, name).await?,
    };
    let fresh = fetch(provider, &key).await?;
    Ok(map_playlist(&fresh, &Playlist::default()))
}

async fn find_created(provider: &SubsonicProvider, name: &str) -> Result<String, CoreError> {
    let reply = provider.call_json("getPlaylists", &[]).await?;
    let rows = reply.playlists.map(|list| list.playlist).unwrap_or_default();
    rows.into_iter()
        .rev()
        .find(|playlist| playlist.name == name && !playlist.id.trim().is_empty())
        .map(|playlist| playlist.id)
        .ok_or_else(|| corrupt(provider, "the server did not send the created playlist"))
}

async fn replace(
    provider: &SubsonicProvider,
    key: &str,
    items: &[String],
    base: Option<&str>,
) -> Result<RemotePlaylist, CoreError> {
    let current = fetch(provider, key).await?;
    check_revision(provider, &current, base)?;
    let mut params = Vec::with_capacity(items.len() + 1);
    params.push(("playlistId".to_owned(), key.to_owned()));
    for item in items {
        params.push(("songId".to_owned(), item.clone()));
    }
    provider.api_json_owned("createPlaylist", params).await?;
    let fresh = fetch(provider, key).await?;
    Ok(map_playlist(&fresh, &current))
}

async fn rename(
    provider: &SubsonicProvider,
    key: &str,
    name: &str,
    base: Option<&str>,
) -> Result<RemotePlaylist, CoreError> {
    let current = fetch(provider, key).await?;
    check_revision(provider, &current, base)?;
    provider
        .call_json("updatePlaylist", &[("playlistId", key), ("name", name)])
        .await?;
    let fresh = fetch(provider, key).await?;
    Ok(map_playlist(&fresh, &current))
}

async fn delete(provider: &SubsonicProvider, key: &str, base: Option<&str>) -> Result<RemotePlaylist, CoreError> {
    let current = fetch(provider, key).await?;
    check_revision(provider, &current, base)?;
    provider.call_json("deletePlaylist", &[("id", key)]).await?;
    let mut gone = map_playlist(&current, &current);
    gone.items.clear();
    gone.revision = None;
    gone.writable = false;
    Ok(gone)
}

async fn fetch(provider: &SubsonicProvider, key: &str) -> Result<Playlist, CoreError> {
    let reply = provider.call_json("getPlaylist", &[("id", key)]).await?;
    let playlist = reply
        .playlist
        .ok_or_else(|| corrupt(provider, "the server did not send the playlist"))?;
    for song in &playlist.entry {
        provider.remember_song(song);
    }
    Ok(playlist)
}

fn check_revision(provider: &SubsonicProvider, current: &Playlist, base: Option<&str>) -> Result<(), CoreError> {
    if base != revision_of(current).as_deref() {
        return Err(CoreError::new(ErrorCode::Conflict, "the playlist changed on the server").from_source(provider.id));
    }
    Ok(())
}

fn map_playlist(detail: &Playlist, fallback: &Playlist) -> RemotePlaylist {
    let key = if detail.id.trim().is_empty() {
        fallback.id.clone()
    } else {
        detail.id.clone()
    };
    let name = if detail.name.trim().is_empty() {
        fallback.name.clone()
    } else {
        detail.name.clone()
    };
    let revision = revision_of(detail).or_else(|| revision_of(fallback));
    let readonly = detail.readonly.or(fallback.readonly).unwrap_or(false);
    let items = detail
        .entry
        .iter()
        .filter(|song| !song.id.is_empty())
        .map(|song| song.id.clone())
        .collect();
    RemotePlaylist {
        key,
        name,
        items,
        revision,
        writable: !readonly,
    }
}

fn revision_of(playlist: &Playlist) -> Option<String> {
    playlist
        .changed
        .as_deref()
        .map(str::trim)
        .filter(|changed| !changed.is_empty())
        .map(str::to_owned)
}

fn corrupt(provider: &SubsonicProvider, message: &'static str) -> CoreError {
    CoreError::new(ErrorCode::Corrupt, message).from_source(provider.id)
}

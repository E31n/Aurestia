//! Playlists on the server.
//!
//! Jellyfin has no single atomic "replace items" call for every case and its item ids can repeat, so entries are
//! moved and removed by the `PlaylistItemId` that `GET /Playlists/{id}/Items` returns. The playlist item's `Etag`
//! is the revision; a stale `base` is `Conflict`.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::provider::{PlaylistWrite, RemotePlaylist};
use au_net::http::Method;

use crate::JellyfinProvider;
use crate::auth::AuthInfo;
use crate::client::attach;
use crate::dto::{
    CreatePlaylistRequest, ItemDto, ItemsResult, PlaylistCreationResult, PlaylistDto, PlaylistShare,
    UpdatePlaylistRequest,
};
use crate::invalid;

const PAGE: usize = 500;

struct Entry {
    entry_id: String,
    item_id: String,
}

struct Details {
    name: String,
    revision: Option<String>,
    can_delete: Option<bool>,
}

pub(crate) async fn playlists(provider: &JellyfinProvider) -> Result<Vec<RemotePlaylist>, CoreError> {
    let auth = provider.auth_info().await?;
    let summaries = list_summaries(provider, &auth).await?;
    let mut out = Vec::with_capacity(summaries.len());
    for summary in summaries {
        let Some(key) = id_of(&summary) else {
            continue;
        };
        let entries = fetch_entries(provider, &auth, key).await?;
        let writable = if summary.can_delete == Some(true) {
            true
        } else {
            let shares = fetch_shares(provider, &auth, key).await?;
            share_can_edit(&shares, &auth.user_id)
        };
        out.push(RemotePlaylist {
            key: key.to_owned(),
            name: summary.name.as_deref().unwrap_or("").trim().to_owned(),
            items: entries.into_iter().map(|entry| entry.item_id).collect(),
            revision: clean_etag(summary.etag.as_deref()),
            writable,
        });
    }
    Ok(out)
}

pub(crate) async fn write_playlist(
    provider: &JellyfinProvider,
    change: &PlaylistWrite,
) -> Result<RemotePlaylist, CoreError> {
    let auth = provider.auth_info().await?;
    match change {
        PlaylistWrite::Create { name, items } => create(provider, &auth, name, items).await,
        PlaylistWrite::Replace { key, items, base } => replace(provider, &auth, key, items, base.as_deref()).await,
        PlaylistWrite::Rename { key, name, base } => rename(provider, &auth, key, name, base.as_deref()).await,
        PlaylistWrite::Delete { key, base } => delete(provider, &auth, key, base.as_deref()).await,
        _ => Err(CoreError::new(ErrorCode::Unsupported, "this source cannot do that").from_source(provider.id)),
    }
}

async fn list_summaries(provider: &JellyfinProvider, auth: &AuthInfo) -> Result<Vec<ItemDto>, CoreError> {
    let mut out = Vec::new();
    let mut start = 0u32;
    loop {
        let mut url = provider.url_for(&["Items"])?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("userId", &auth.user_id);
            pairs.append_pair("recursive", "true");
            pairs.append_pair("includeItemTypes", "Playlist");
            pairs.append_pair("startIndex", &start.to_string());
            pairs.append_pair("limit", &PAGE.to_string());
            pairs.append_pair("fields", "Etag,CanDelete");
            pairs.append_pair("enableUserData", "false");
            pairs.append_pair("enableImages", "false");
        }
        let page: ItemsResult = provider.get_json(url, Some(&auth.token)).await?;
        let returned = page.items.len();
        out.extend(page.items);
        let next = start.saturating_add(u32::try_from(returned).unwrap_or(u32::MAX));
        if !has_more(next, returned, page.total_record_count) {
            break;
        }
        start = next;
    }
    Ok(out)
}

async fn fetch_entries(provider: &JellyfinProvider, auth: &AuthInfo, key: &str) -> Result<Vec<Entry>, CoreError> {
    let mut out = Vec::new();
    let mut start = 0u32;
    loop {
        let mut url = provider.url_for(&["Playlists", key, "Items"])?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("userId", &auth.user_id);
            pairs.append_pair("startIndex", &start.to_string());
            pairs.append_pair("limit", &PAGE.to_string());
            pairs.append_pair("enableImages", "false");
            pairs.append_pair("enableUserData", "false");
        }
        let page: ItemsResult = provider.get_json(url, Some(&auth.token)).await?;
        let returned = page.items.len();
        for item in &page.items {
            let Some(item_id) = item
                .id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                continue;
            };
            let entry_id = item
                .playlist_item_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or(item_id);
            out.push(Entry {
                entry_id: entry_id.to_owned(),
                item_id: item_id.to_owned(),
            });
        }
        let next = start.saturating_add(u32::try_from(returned).unwrap_or(u32::MAX));
        if !has_more(next, returned, page.total_record_count) {
            break;
        }
        start = next;
    }
    Ok(out)
}

async fn fetch_details(provider: &JellyfinProvider, auth: &AuthInfo, key: &str) -> Result<Details, CoreError> {
    let mut url = provider.url_for(&["Items", key])?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("userId", &auth.user_id);
        pairs.append_pair("fields", "Etag,CanDelete");
    }
    let item: ItemDto = provider.get_json(url, Some(&auth.token)).await?;
    Ok(Details {
        name: item.name.as_deref().unwrap_or("").trim().to_owned(),
        revision: clean_etag(item.etag.as_deref()),
        can_delete: item.can_delete,
    })
}

async fn fetch_shares(
    provider: &JellyfinProvider,
    auth: &AuthInfo,
    key: &str,
) -> Result<Vec<PlaylistShare>, CoreError> {
    let url = provider.url_for(&["Playlists", key])?;
    let dto: PlaylistDto = provider.get_json(url, Some(&auth.token)).await?;
    Ok(dto.shares.unwrap_or_default())
}

async fn load_remote(provider: &JellyfinProvider, auth: &AuthInfo, key: &str) -> Result<RemotePlaylist, CoreError> {
    let details = fetch_details(provider, auth, key).await?;
    let entries = fetch_entries(provider, auth, key).await?;
    let writable = if details.can_delete == Some(true) {
        true
    } else {
        let shares = fetch_shares(provider, auth, key).await?;
        share_can_edit(&shares, &auth.user_id)
    };
    Ok(RemotePlaylist {
        key: key.to_owned(),
        name: details.name,
        items: entries.into_iter().map(|entry| entry.item_id).collect(),
        revision: details.revision,
        writable,
    })
}

async fn create(
    provider: &JellyfinProvider,
    auth: &AuthInfo,
    name: &str,
    items: &[String],
) -> Result<RemotePlaylist, CoreError> {
    let url = provider.url_for(&["Playlists"])?;
    let body = CreatePlaylistRequest {
        name,
        ids: items,
        user_id: &auth.user_id,
        media_type: "Audio",
    };
    let response = provider.post_json(url, &auth.token, &body).await?;
    let created: PlaylistCreationResult = response.json().map_err(|error| attach(error, provider.id))?;
    let key = created
        .id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| corrupt(provider, "the server did not send the created playlist"))?;
    load_remote(provider, auth, key).await
}

async fn replace(
    provider: &JellyfinProvider,
    auth: &AuthInfo,
    key: &str,
    items: &[String],
    base: Option<&str>,
) -> Result<RemotePlaylist, CoreError> {
    let key = checked_key(provider, key)?;
    let details = fetch_details(provider, auth, key).await?;
    check_revision(provider, &details, base)?;
    let entries = fetch_entries(provider, auth, key).await?;

    let mut used = vec![false; entries.len()];
    let mut additions = Vec::new();
    for item in items {
        match entries
            .iter()
            .enumerate()
            .position(|(index, entry)| !used[index] && entry.item_id == *item)
        {
            Some(index) => used[index] = true,
            None => additions.push(item.clone()),
        }
    }
    let removals: Vec<String> = entries
        .iter()
        .enumerate()
        .filter(|(index, _)| !used[*index])
        .map(|(_, entry)| entry.entry_id.clone())
        .collect();

    if !removals.is_empty() {
        let mut url = provider.url_for(&["Playlists", key, "Items"])?;
        url.query_pairs_mut().append_pair("entryIds", &removals.join(","));
        provider.send_no_body(Method::Delete, url, &auth.token).await?;
    }
    if !additions.is_empty() {
        let mut url = provider.url_for(&["Playlists", key, "Items"])?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("ids", &additions.join(","));
            pairs.append_pair("userId", &auth.user_id);
        }
        provider.send_no_body(Method::Post, url, &auth.token).await?;
    }

    let current: Vec<Entry> = if additions.is_empty() {
        entries
            .into_iter()
            .enumerate()
            .filter(|(index, _)| used[*index])
            .map(|(_, entry)| entry)
            .collect()
    } else {
        fetch_entries(provider, auth, key).await?
    };
    reorder(provider, auth, key, &current, items).await?;
    load_remote(provider, auth, key).await
}

async fn reorder(
    provider: &JellyfinProvider,
    auth: &AuthInfo,
    key: &str,
    current: &[Entry],
    items: &[String],
) -> Result<(), CoreError> {
    let mut used = vec![false; current.len()];
    let mut wanted = Vec::with_capacity(current.len());
    for item in items {
        if let Some(index) = current
            .iter()
            .enumerate()
            .position(|(index, entry)| !used[index] && entry.item_id == *item)
        {
            used[index] = true;
            wanted.push(index);
        }
    }
    for (index, was_used) in used.iter().enumerate() {
        if !was_used {
            wanted.push(index);
        }
    }

    let mut order: Vec<usize> = (0..current.len()).collect();
    for (position, &wanted_entry) in wanted.iter().enumerate() {
        if order[position] == wanted_entry {
            continue;
        }
        let from = order
            .iter()
            .position(|&index| index == wanted_entry)
            .unwrap_or(position);
        let new_index = position.to_string();
        let url = provider.url_for(&[
            "Playlists",
            key,
            "Items",
            &current[wanted_entry].entry_id,
            "Move",
            new_index.as_str(),
        ])?;
        provider.send_no_body(Method::Post, url, &auth.token).await?;
        let moved = order.remove(from);
        order.insert(position, moved);
    }
    Ok(())
}

async fn rename(
    provider: &JellyfinProvider,
    auth: &AuthInfo,
    key: &str,
    name: &str,
    base: Option<&str>,
) -> Result<RemotePlaylist, CoreError> {
    let key = checked_key(provider, key)?;
    let details = fetch_details(provider, auth, key).await?;
    check_revision(provider, &details, base)?;
    let url = provider.url_for(&["Playlists", key])?;
    let body = UpdatePlaylistRequest { name };
    let _ = provider.post_json(url, &auth.token, &body).await?;
    load_remote(provider, auth, key).await
}

async fn delete(
    provider: &JellyfinProvider,
    auth: &AuthInfo,
    key: &str,
    base: Option<&str>,
) -> Result<RemotePlaylist, CoreError> {
    let key = checked_key(provider, key)?;
    let details = fetch_details(provider, auth, key).await?;
    check_revision(provider, &details, base)?;
    let url = provider.url_for(&["Items", key])?;
    provider.send_no_body(Method::Delete, url, &auth.token).await?;
    Ok(RemotePlaylist {
        key: key.to_owned(),
        name: details.name,
        items: Vec::new(),
        revision: None,
        writable: false,
    })
}

fn checked_key<'a>(provider: &JellyfinProvider, key: &'a str) -> Result<&'a str, CoreError> {
    let key = key.trim();
    if key.is_empty() {
        return Err(invalid(provider.id, "empty Jellyfin playlist id"));
    }
    Ok(key)
}

fn check_revision(provider: &JellyfinProvider, details: &Details, base: Option<&str>) -> Result<(), CoreError> {
    if base.map(str::trim) != details.revision.as_deref() {
        return Err(
            CoreError::new(ErrorCode::Conflict, "the playlist changed on the server").from_source(provider.id)
        );
    }
    Ok(())
}

fn share_can_edit(shares: &[PlaylistShare], user_id: &str) -> bool {
    let user_id = user_id.trim();
    shares.iter().any(|share| {
        share
            .user_id
            .as_deref()
            .is_some_and(|id| id.trim().eq_ignore_ascii_case(user_id))
            && share.can_edit.unwrap_or(false)
    })
}

fn id_of(item: &ItemDto) -> Option<&str> {
    item.id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn clean_etag(etag: Option<&str>) -> Option<String> {
    etag.map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn has_more(next: u32, returned: usize, total: Option<u32>) -> bool {
    if returned == 0 {
        return false;
    }
    match total {
        Some(total) => next < total,
        None => returned >= PAGE,
    }
}

fn corrupt(provider: &JellyfinProvider, message: &'static str) -> CoreError {
    CoreError::new(ErrorCode::Corrupt, message).from_source(provider.id)
}

//! A server can merge songs from multiple folders into the same album.
//! Use folder-scoped song pages for membership. Album details only supply metadata.

use std::collections::{BTreeMap, BTreeSet};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::provider::{ScanBatch, ScanSink, SyncCursor, valid_library_id};

use crate::SubsonicProvider;
use crate::mapping::map_track;
use crate::model::{Album, Reply};
use crate::scan::{FETCH_WINDOW, join_all};

pub(crate) const FOLDER_CURSOR: &str = "folders-v1";

pub(crate) fn server_id(value: serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(id) if valid_library_id(&id) => Some(id),
        serde_json::Value::Number(id) if id.is_u64() => Some(id.to_string()),
        _ => None,
    }
}

impl SubsonicProvider {
    pub(crate) async fn music_folders(&self) -> Result<Vec<(String, String)>, CoreError> {
        let folders = self
            .api_json("getMusicFolders", &[])
            .await?
            .music_folders
            .ok_or_else(|| CoreError::new(ErrorCode::Corrupt, "missing music folders").from_source(self.id))?;
        let mut result = Vec::new();
        for folder in folders.folders {
            let Some(id) = server_id(folder.id) else { continue };
            if !result.iter().any(|(key, _)| key == &id) {
                let name = folder
                    .name
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| id.clone());
                result.push((id, name));
            }
        }
        Ok(result)
    }

    pub(crate) async fn selected_folders(&self) -> Result<Option<&[String]>, CoreError> {
        let Some(ids) = self.libraries.as_ref().map_err(Clone::clone)? else {
            return Ok(None);
        };
        let folders = self.music_folders().await?;
        if ids.iter().any(|id| !folders.iter().any(|(key, _)| key == id)) {
            return Err(
                CoreError::new(ErrorCode::InvalidInput, "a selected music folder is unavailable").from_source(self.id),
            );
        }
        Ok(Some(ids))
    }

    pub(crate) async fn folders(&self) -> Result<Vec<Option<&str>>, CoreError> {
        Ok(match self.selected_folders().await? {
            Some(ids) => ids.iter().map(|id| Some(id.as_str())).collect(),
            None => vec![None],
        })
    }

    pub(crate) async fn in_folder<'a>(
        &self,
        folder: Option<&'a str>,
        method: &str,
        params: &[(&'a str, &'a str)],
    ) -> Result<Reply, CoreError> {
        let mut params = params.to_vec();
        params.extend(folder.map(|id| ("musicFolderId", id)));
        self.api_json(method, &params).await
    }

    pub(crate) async fn songs(
        &self,
        folder: Option<&str>,
        query: &str,
        count: u32,
        offset: usize,
    ) -> Result<Reply, CoreError> {
        self.in_folder(
            folder,
            "search3",
            &[
                ("query", query),
                ("artistCount", "0"),
                ("albumCount", "0"),
                ("songCount", &count.to_string()),
                ("songOffset", &offset.to_string()),
            ],
        )
        .await
    }
}

pub(crate) async fn scan(
    provider: &SubsonicProvider,
    folders: &[String],
    incremental: bool,
    sink: &mut dyn ScanSink,
) -> Result<SyncCursor, CoreError> {
    let mut seen = BTreeSet::new();
    let mut albums = BTreeMap::<String, Album>::new();
    let cancelled = || CoreError::new(ErrorCode::Cancelled, "scan cancelled").from_source(provider.id);
    let invalid = || CoreError::new(ErrorCode::Corrupt, "incomplete music folder listing").from_source(provider.id);
    for folder in folders {
        let mut offset = 0;
        let mut first_ids = BTreeSet::new();
        loop {
            if sink.cancelled() {
                return Err(cancelled());
            }
            let reply = provider.songs(Some(folder), "\"\"", 500, offset).await?;
            let songs = reply
                .search_result3
                .ok_or_else(|| {
                    CoreError::new(ErrorCode::Corrupt, "missing search result for music folder")
                        .from_source(provider.id)
                })?
                .song;
            let count = songs.len();
            // Servers may cap pages well below the requested size.
            if count == 0 {
                break;
            }
            if count > 500 || songs.first().is_some_and(|song| !first_ids.insert(song.id.clone())) {
                return Err(CoreError::new(
                    ErrorCode::Corrupt,
                    format!("invalid or repeated music folder page at offset {offset}"),
                )
                .from_source(provider.id));
            }
            let mut selected = Vec::new();
            let mut needed = BTreeSet::new();
            for mut song in songs {
                if song.id.trim().is_empty() {
                    return Err(invalid());
                }
                if seen.insert(song.id.clone()) {
                    let album = song.album_id.take().and_then(server_id);
                    if let Some(id) = &album
                        && !albums.contains_key(id)
                    {
                        needed.insert(id.clone());
                    }
                    selected.push((song, album));
                }
            }
            let needed: Vec<_> = needed.into_iter().collect();
            for window in needed.chunks(FETCH_WINDOW) {
                if sink.cancelled() {
                    return Err(cancelled());
                }
                let requests = window.iter().map(|id| provider.get_album(id)).collect();
                for (id, result) in window.iter().zip(join_all(requests).await) {
                    let mut album = result?;
                    if album.id != *id {
                        return Err(invalid());
                    }
                    // A sibling song can belong to an excluded folder. Never cache or emit it.
                    album.song = Vec::new();
                    albums.insert(id.clone(), album);
                }
            }
            if sink.cancelled() {
                return Err(cancelled());
            }
            if !selected.is_empty() {
                let upserts = selected
                    .into_iter()
                    .map(|(song, id)| {
                        provider.remember_song(&song);
                        map_track(id.as_ref().and_then(|id| albums.get(id)), &song)
                    })
                    .collect();
                sink.batch(ScanBatch {
                    upserts,
                    done: seen.len() as u32,
                    ..Default::default()
                })
                .await?;
            }
            offset = offset.checked_add(count).ok_or_else(invalid)?;
        }
    }
    // Full scans already reconcile unseen IDs in the ingest sink.
    if incremental {
        let removed: Vec<_> = sink
            .known()
            .await?
            .into_keys()
            .filter(|id| !seen.contains(id))
            .collect();
        let mut done = seen.len() as u32;
        for chunk in removed.chunks(500) {
            if sink.cancelled() {
                return Err(cancelled());
            }
            done = done.saturating_add(chunk.len() as u32);
            sink.batch(ScanBatch {
                removed: chunk.to_vec(),
                done,
                ..Default::default()
            })
            .await?;
        }
    }
    if sink.cancelled() {
        return Err(cancelled());
    }
    Ok(SyncCursor(FOLDER_CURSOR.into()))
}

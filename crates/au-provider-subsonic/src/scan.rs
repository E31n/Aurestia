//! Listing albums, skipping unchanged ones and handing songs to the sink.

use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;
use std::task::{Context, Poll};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::provider::{RemoteTrack, ScanBatch, ScanSink, SyncCursor};
use au_contracts::rt::BoxFut;
use serde::{Deserialize, Serialize};

use crate::SubsonicProvider;
use crate::mapping::{album_fingerprint, map_track};
use crate::model::{Album, ScanStatus};

const PAGE_SIZE: usize = 500;
const PAGE_SIZE_TEXT: &str = "500";
const BATCH_SIZE: usize = 500;
pub(crate) const FETCH_WINDOW: usize = 4;
const CURSOR_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct ScanCursor {
    version: u32,
    albums: BTreeMap<String, CursorAlbum>,
}

#[derive(Serialize, Deserialize)]
struct CursorAlbum {
    fingerprint: String,
    items: Vec<String>,
}

struct FetchJob {
    album: Album,
    fingerprint: String,
    old_items: Option<Vec<String>>,
}

struct Outgoing<'a> {
    id: SourceId,
    sink: &'a mut dyn ScanSink,
    pending: Vec<RemoteTrack>,
    done: u32,
    estimate_total: u32,
}

impl Outgoing<'_> {
    fn check(&self) -> Result<(), CoreError> {
        if self.sink.cancelled() {
            Err(cancelled(self.id))
        } else {
            Ok(())
        }
    }

    async fn flush_over(&mut self) -> Result<(), CoreError> {
        while self.pending.len() > BATCH_SIZE {
            self.check()?;
            let upserts: Vec<RemoteTrack> = self.pending.drain(..BATCH_SIZE).collect();
            self.done = self.done.saturating_add(count(upserts.len()));
            let batch = ScanBatch {
                upserts,
                removed: Vec::new(),
                done: self.done,
                total: Some(self.estimate_total.max(self.done)),
            };
            self.sink.batch(batch).await?;
        }
        Ok(())
    }

    async fn flush_rest(&mut self, total: u32) -> Result<(), CoreError> {
        if self.pending.is_empty() {
            return Ok(());
        }
        self.check()?;
        let upserts = std::mem::take(&mut self.pending);
        self.done = self.done.saturating_add(count(upserts.len()));
        let batch = ScanBatch {
            upserts,
            removed: Vec::new(),
            done: self.done,
            total: Some(total),
        };
        self.sink.batch(batch).await?;
        Ok(())
    }

    async fn send_unchanged(&mut self, items: &[String]) -> Result<(), CoreError> {
        for chunk in items.chunks(BATCH_SIZE) {
            self.check()?;
            self.sink.unchanged(chunk.to_vec()).await?;
        }
        Ok(())
    }

    async fn send_removed(&mut self, removed: &[String], total: u32) -> Result<(), CoreError> {
        for chunk in removed.chunks(BATCH_SIZE) {
            self.check()?;
            self.done = self.done.saturating_add(count(chunk.len()));
            let batch = ScanBatch {
                upserts: Vec::new(),
                removed: chunk.to_vec(),
                done: self.done,
                total: Some(total),
            };
            self.sink.batch(batch).await?;
        }
        Ok(())
    }
}

struct JoinAll<'a, T> {
    futures: Vec<BoxFut<'a, T>>,
    results: Vec<Option<T>>,
}

impl<T: Unpin> Future for JoinAll<'_, T> {
    type Output = Vec<T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Vec<T>> {
        let this = self.get_mut();
        let mut pending = 0usize;
        for (index, future) in this.futures.iter_mut().enumerate() {
            if this.results[index].is_some() {
                continue;
            }
            match future.as_mut().poll(cx) {
                Poll::Ready(value) => this.results[index] = Some(value),
                Poll::Pending => pending = pending.saturating_add(1),
            }
        }
        if pending > 0 {
            return Poll::Pending;
        }
        Poll::Ready(this.results.iter_mut().filter_map(Option::take).collect())
    }
}

pub(crate) async fn join_all<'a, T: Unpin>(futures: Vec<BoxFut<'a, T>>) -> Vec<T> {
    let count = futures.len();
    JoinAll {
        futures,
        results: (0..count).map(|_| None).collect(),
    }
    .await
}

fn count(items: usize) -> u32 {
    u32::try_from(items).unwrap_or(u32::MAX)
}

fn cancelled(id: SourceId) -> CoreError {
    CoreError::new(ErrorCode::Cancelled, "scan cancelled").from_source(id)
}

fn parse_cursor(cursor: &SyncCursor, id: SourceId) -> Result<ScanCursor, CoreError> {
    let parsed: ScanCursor = serde_json::from_str(&cursor.0)
        .map_err(|_| CoreError::new(ErrorCode::InvalidInput, "invalid scan cursor").from_source(id))?;
    if parsed.version != CURSOR_VERSION {
        return Err(CoreError::new(ErrorCode::InvalidInput, "invalid scan cursor").from_source(id));
    }
    Ok(parsed)
}

pub(crate) async fn run(
    provider: &SubsonicProvider,
    since: Option<SyncCursor>,
    sink: &mut dyn ScanSink,
) -> Result<SyncCursor, CoreError> {
    if sink.cancelled() {
        return Err(cancelled(provider.id));
    }
    let old = match (&since, provider.libraries.as_ref().map_err(Clone::clone)?) {
        (Some(cursor), None) => Some(parse_cursor(cursor, provider.id)?),
        (Some(cursor), Some(_)) if cursor.0 != crate::libraries::FOLDER_CURSOR => {
            return Err(CoreError::new(ErrorCode::InvalidInput, "invalid folder cursor").from_source(provider.id));
        }
        _ => None,
    };
    provider.ensure_extensions().await;
    let status = provider.get_scan_status().await?;
    if status.scanning {
        return match since {
            Some(cursor) => Ok(cursor),
            None => {
                Err(CoreError::new(ErrorCode::Conflict, "the server is scanning its library").from_source(provider.id))
            }
        };
    }
    if let Some(ids) = provider.selected_folders().await? {
        return crate::libraries::scan(provider, ids, since.is_some(), sink).await;
    }
    let mut current_ids = BTreeSet::new();
    let albums = provider.list_albums(sink, &mut current_ids).await?;
    let mut new_albums: BTreeMap<String, CursorAlbum> = BTreeMap::new();
    let mut unchanged_items: Vec<String> = Vec::new();
    let mut fetch_jobs: Vec<FetchJob> = Vec::new();
    for album in albums {
        let fingerprint = album_fingerprint(&album);
        match old.as_ref().and_then(|data| data.albums.get(&album.id)) {
            Some(previous) if previous.fingerprint == fingerprint => {
                unchanged_items.extend(previous.items.iter().cloned());
                new_albums.insert(
                    album.id.clone(),
                    CursorAlbum {
                        fingerprint,
                        items: previous.items.clone(),
                    },
                );
            }
            previous => {
                let old_items = previous.map(|value| value.items.clone());
                fetch_jobs.push(FetchJob {
                    album,
                    fingerprint,
                    old_items,
                });
            }
        }
    }
    let mut removed: Vec<String> = Vec::new();
    if let Some(data) = &old {
        for (id, previous) in &data.albums {
            if !current_ids.contains(id) {
                removed.extend(previous.items.iter().cloned());
            }
        }
    }
    let estimate_total = fetch_jobs
        .iter()
        .map(|job| job.album.song_count)
        .fold(0u32, u32::saturating_add)
        .saturating_add(count(removed.len()));
    let mut out = Outgoing {
        id: provider.id,
        sink,
        pending: Vec::new(),
        done: 0,
        estimate_total,
    };
    let mut index = 0usize;
    while index < fetch_jobs.len() {
        out.check()?;
        let end = (index + FETCH_WINDOW).min(fetch_jobs.len());
        let window = &fetch_jobs[index..end];
        let futures = window
            .iter()
            .map(|job| provider.get_album(job.album.id.as_str()))
            .collect::<Vec<_>>();
        let results = join_all(futures).await;
        let mut fetched: Vec<(usize, Album)> = Vec::with_capacity(results.len());
        for (offset, result) in results.into_iter().enumerate() {
            fetched.push((offset, result?));
        }
        for (offset, detail) in fetched {
            let job = &window[offset];
            let mut item_ids = Vec::with_capacity(detail.song.len());
            let mut tracks = Vec::with_capacity(detail.song.len());
            for song in &detail.song {
                if song.id.trim().is_empty() {
                    return Err(
                        CoreError::new(ErrorCode::Corrupt, "the server returned a song without an id")
                            .from_source(provider.id),
                    );
                }
                item_ids.push(song.id.clone());
                provider.remember_song(song);
                tracks.push(map_track(Some(&detail), song));
            }
            if let Some(old_items) = &job.old_items {
                let new_ids: BTreeSet<&str> = item_ids.iter().map(String::as_str).collect();
                for old_item in old_items {
                    if !new_ids.contains(old_item.as_str()) {
                        removed.push(old_item.clone());
                    }
                }
            }
            new_albums.insert(
                job.album.id.clone(),
                CursorAlbum {
                    fingerprint: job.fingerprint.clone(),
                    items: item_ids,
                },
            );
            out.pending.extend(tracks);
        }
        out.flush_over().await?;
        index = end;
    }
    out.check()?;
    let current_items: BTreeSet<&str> = new_albums
        .values()
        .flat_map(|album| album.items.iter().map(String::as_str))
        .collect();
    removed.retain(|item| !current_items.contains(item.as_str()));
    let total = out
        .done
        .saturating_add(count(out.pending.len()))
        .saturating_add(count(removed.len()));
    out.flush_rest(total).await?;
    out.send_unchanged(&unchanged_items).await?;
    out.send_removed(&removed, total).await?;
    let cursor = ScanCursor {
        version: CURSOR_VERSION,
        albums: new_albums,
    };
    let encoded = serde_json::to_string(&cursor)
        .map_err(|_| CoreError::new(ErrorCode::Internal, "cannot save the scan cursor").from_source(provider.id))?;
    Ok(SyncCursor(encoded))
}

impl SubsonicProvider {
    async fn get_scan_status(&self) -> Result<ScanStatus, CoreError> {
        let reply = self.api_json("getScanStatus", &[]).await?;
        Ok(reply.scan_status.unwrap_or_default())
    }

    async fn list_albums(&self, sink: &mut dyn ScanSink, ids: &mut BTreeSet<String>) -> Result<Vec<Album>, CoreError> {
        let mut albums: Vec<Album> = Vec::new();
        let mut offset: u32 = 0;
        loop {
            if sink.cancelled() {
                return Err(cancelled(self.id));
            }
            let offset_text = offset.to_string();
            let reply = self
                .api_json(
                    "getAlbumList2",
                    &[
                        ("type", "alphabeticalByName"),
                        ("size", PAGE_SIZE_TEXT),
                        ("offset", offset_text.as_str()),
                    ],
                )
                .await?;
            let page = reply
                .album_list2
                .ok_or_else(|| {
                    CoreError::new(ErrorCode::Corrupt, "the server omitted the album list").from_source(self.id)
                })?
                .album;
            // A repeated page or a missing id makes the removal list unreliable.
            for album in &page {
                if album.id.trim().is_empty() || !ids.insert(album.id.clone()) {
                    return Err(
                        CoreError::new(ErrorCode::Corrupt, "invalid or repeated album in the listing")
                            .from_source(self.id),
                    );
                }
            }
            let len = page.len();
            albums.extend(page);
            if len < PAGE_SIZE {
                break;
            }
            offset = offset.saturating_add(u32::try_from(len).unwrap_or(u32::MAX));
        }
        Ok(albums)
    }

    pub(crate) fn get_album<'a>(&'a self, id: &'a str) -> BoxFut<'a, Result<Album, CoreError>> {
        Box::pin(async move {
            let reply = self.api_json("getAlbum", &[("id", id)]).await?;
            reply.album.ok_or_else(|| {
                CoreError::new(ErrorCode::NotFound, "the server did not return the album").from_source(self.id)
            })
        })
    }
}

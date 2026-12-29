//! Full and incremental scans of the music libraries only.

use std::collections::BTreeSet;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::provider::{RemoteTrack, ScanBatch, ScanSink, SyncCursor};

use crate::JellyfinProvider;
use crate::auth::AuthInfo;
use crate::client::{ItemQuery, MinDate, attach};
use crate::dto::{ItemDto, ItemsResult};
use crate::invalid;
use crate::map::map_track;
use crate::time::{cursor_from_ms, is_cursor};

const BATCH_SIZE: u32 = 500;
const BATCH_LEN: usize = 500;

pub(crate) async fn run(
    provider: &JellyfinProvider,
    since: Option<SyncCursor>,
    sink: &mut dyn ScanSink,
) -> Result<SyncCursor, CoreError> {
    let id = provider.id;
    if sink.cancelled() {
        return Err(cancelled(id));
    }
    let started_at = provider.rt.unix_ms();
    let min_date = match &since {
        Some(since) => {
            let text = since.0.trim();
            if !is_cursor(text) {
                return Err(invalid(id, "invalid Jellyfin scan cursor"));
            }
            Some(text.to_owned())
        }
        None => None,
    };
    let auth = provider.auth_info().await?;
    let views = provider.music_views(&auth).await?;
    match min_date {
        Some(min_date) => incremental(provider, &auth, &views, &min_date, sink).await?,
        None => full(provider, &auth, &views, sink).await?,
    }
    cursor_from_ms(started_at)
        .map(SyncCursor)
        .ok_or_else(|| CoreError::new(ErrorCode::Internal, "the scan time is outside the cursor range").from_source(id))
}

async fn full(
    provider: &JellyfinProvider,
    auth: &AuthInfo,
    views: &[ItemDto],
    sink: &mut dyn ScanSink,
) -> Result<(), CoreError> {
    let id = provider.id;
    let mut done: u32 = 0;
    let mut seen = BTreeSet::new();
    for view in views {
        let view_id = view.id.as_deref().unwrap_or_default();
        let mut start: u32 = 0;
        let mut first_ids = BTreeSet::new();
        loop {
            if sink.cancelled() {
                return Err(cancelled(id));
            }
            let page = provider
                .items_page(
                    auth,
                    &ItemQuery {
                        view: Some(view_id),
                        start,
                        limit: BATCH_SIZE,
                        min_date: None,
                        search: None,
                        detailed: true,
                    },
                )
                .await?;
            if sink.cancelled() {
                return Err(cancelled(id));
            }
            check_page(id, start, &page, &mut first_ids)?;
            let returned = page.items.len();
            let upserts = page
                .items
                .iter()
                .filter_map(map_track)
                .filter(|track| views.len() == 1 || seen.insert(track.item.clone()))
                .collect();
            send_upserts(sink, id, upserts, &mut done).await?;
            let next = start.saturating_add(u32::try_from(returned).unwrap_or(u32::MAX));
            if !has_more(next, returned, page.total_record_count) {
                break;
            }
            start = next;
        }
    }
    Ok(())
}

async fn incremental(
    provider: &JellyfinProvider,
    auth: &AuthInfo,
    views: &[ItemDto],
    min_date: &str,
    sink: &mut dyn ScanSink,
) -> Result<(), CoreError> {
    let id = provider.id;
    let known = sink.known().await.map_err(|error| attach(error, id))?;
    let known_ids: BTreeSet<String> = known.into_keys().collect();

    // MinDateLastSaved only reports what changed. The current ids tell what is gone.
    let mut current_ids: BTreeSet<String> = BTreeSet::new();
    for view in views {
        let view_id = view.id.as_deref().unwrap_or_default();
        let mut start: u32 = 0;
        let mut first_ids = BTreeSet::new();
        loop {
            if sink.cancelled() {
                return Err(cancelled(id));
            }
            let page = provider
                .items_page(
                    auth,
                    &ItemQuery {
                        view: Some(view_id),
                        start,
                        limit: BATCH_SIZE,
                        min_date: None,
                        search: None,
                        detailed: false,
                    },
                )
                .await?;
            check_page(id, start, &page, &mut first_ids)?;
            let returned = page.items.len();
            for item in &page.items {
                if let Some(item_id) = item.id.as_deref().map(str::trim).filter(|value| !value.is_empty()) {
                    current_ids.insert(item_id.to_owned());
                }
            }
            let next = start.saturating_add(u32::try_from(returned).unwrap_or(u32::MAX));
            if !has_more(next, returned, page.total_record_count) {
                break;
            }
            start = next;
        }
    }

    let mut changed_ids: BTreeSet<String> = BTreeSet::new();
    let mut done: u32 = 0;
    // The server ANDs both filters instead of ORing them, so metadata and user-data changes need two requests.
    // minDateLastSavedForUser brings in likes made on the server, which do not move DateLastSaved.
    for filter in [MinDate::LastSaved(min_date), MinDate::LastSavedForUser(min_date)] {
        changed(provider, auth, views, filter, sink, &mut changed_ids, &mut done).await?;
    }

    let unchanged: Vec<String> = known_ids
        .iter()
        .filter(|item| current_ids.contains(*item) && !changed_ids.contains(*item))
        .cloned()
        .collect();
    for chunk in unchanged.chunks(BATCH_LEN) {
        if sink.cancelled() {
            return Err(cancelled(id));
        }
        sink.unchanged(chunk.to_vec())
            .await
            .map_err(|error| attach(error, id))?;
    }

    let removed: Vec<String> = known_ids
        .iter()
        .filter(|item| !current_ids.contains(*item) && !changed_ids.contains(*item))
        .cloned()
        .collect();
    for chunk in removed.chunks(BATCH_LEN) {
        if sink.cancelled() {
            return Err(cancelled(id));
        }
        done = done.saturating_add(u32::try_from(chunk.len()).unwrap_or(u32::MAX));
        let batch = ScanBatch {
            upserts: Vec::new(),
            removed: chunk.to_vec(),
            done,
            total: None,
        };
        sink.batch(batch).await.map_err(|error| attach(error, id))?;
    }
    Ok(())
}

async fn changed(
    provider: &JellyfinProvider,
    auth: &AuthInfo,
    views: &[ItemDto],
    min_date: MinDate<'_>,
    sink: &mut dyn ScanSink,
    changed_ids: &mut BTreeSet<String>,
    done: &mut u32,
) -> Result<(), CoreError> {
    let id = provider.id;
    for view in views {
        let view_id = view.id.as_deref().unwrap_or_default();
        let mut start: u32 = 0;
        let mut first_ids = BTreeSet::new();
        loop {
            if sink.cancelled() {
                return Err(cancelled(id));
            }
            let page = provider
                .items_page(
                    auth,
                    &ItemQuery {
                        view: Some(view_id),
                        start,
                        limit: BATCH_SIZE,
                        min_date: Some(min_date),
                        search: None,
                        detailed: true,
                    },
                )
                .await?;
            check_page(id, start, &page, &mut first_ids)?;
            let returned = page.items.len();
            let mut upserts = Vec::new();
            for track in page.items.iter().filter_map(map_track) {
                if changed_ids.insert(track.item.clone()) {
                    upserts.push(track);
                }
            }
            send_upserts(sink, id, upserts, done).await?;
            let next = start.saturating_add(u32::try_from(returned).unwrap_or(u32::MAX));
            if !has_more(next, returned, page.total_record_count) {
                break;
            }
            start = next;
        }
    }
    Ok(())
}

async fn send_upserts(
    sink: &mut dyn ScanSink,
    id: SourceId,
    upserts: Vec<RemoteTrack>,
    done: &mut u32,
) -> Result<(), CoreError> {
    let mut left = upserts.into_iter();
    loop {
        if sink.cancelled() {
            return Err(cancelled(id));
        }
        let chunk: Vec<RemoteTrack> = left.by_ref().take(BATCH_LEN).collect();
        if chunk.is_empty() {
            break;
        }
        *done = done.saturating_add(u32::try_from(chunk.len()).unwrap_or(u32::MAX));
        let batch = ScanBatch {
            upserts: chunk,
            removed: Vec::new(),
            done: *done,
            total: None,
        };
        sink.batch(batch).await.map_err(|error| attach(error, id))?;
    }
    Ok(())
}

// A partial listing must not mark the rest of the library as removed.
// A server ignoring startIndex can also repeat a full page indefinitely.
fn check_page(id: SourceId, start: u32, page: &ItemsResult, first_ids: &mut BTreeSet<String>) -> Result<(), CoreError> {
    if page.items.is_empty() && page.total_record_count.is_some_and(|total| start < total) {
        return Err(invalid(id, "Jellyfin ended the listing before its reported total"));
    }
    for (index, item) in page.items.iter().enumerate() {
        let Some(key) = item.id.as_deref().map(str::trim).filter(|key| !key.is_empty()) else {
            return Err(invalid(id, "Jellyfin returned a song without an id"));
        };
        if index == 0 && !first_ids.insert(key.to_owned()) {
            return Err(invalid(id, "Jellyfin repeated a page of songs"));
        }
    }
    Ok(())
}

fn has_more(next: u32, returned: usize, total: Option<u32>) -> bool {
    if returned == 0 {
        return false;
    }
    match total {
        Some(total) => next < total,
        None => returned >= BATCH_LEN,
    }
}

fn cancelled(id: SourceId) -> CoreError {
    CoreError::new(ErrorCode::Cancelled, "scan cancelled").from_source(id)
}

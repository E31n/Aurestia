//! Recently added, played and on this day.

use std::collections::{BTreeMap, BTreeSet};

use au_contracts::engine::{AlbumFilter, AlbumSort, AlbumSortKey, RecentItem, RecentKind};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, UnixMs};
use au_contracts::model::Track;
use au_store::db::Db;
use au_store::library::LibraryRepo;
use au_store::state::StateRepo;

use crate::spine::EngineCx;

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;

pub(super) async fn recent(cx: &EngineCx, db: &Db, what: RecentKind, limit: u32) -> Result<Vec<RecentItem>, CoreError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    match what {
        RecentKind::Added => added(db, limit).await,
        RecentKind::Played => played(db, limit).await,
        RecentKind::Liked => {
            let likes = StateRepo::new(db.clone()).recent_likes(limit).await?;
            let ids: Vec<_> = likes.iter().map(|&(id, _)| id).collect();
            let mut tracks = tracks_by_id(db, &ids).await?;
            Ok(likes
                .into_iter()
                .filter_map(|(id, at)| {
                    Some(RecentItem {
                        track: Some(tracks.remove(&id)?),
                        at,
                        album: None,
                    })
                })
                .collect())
        }
        RecentKind::OnThisDay => on_this_day(cx, db, limit).await,
        _ => Err(CoreError::new(
            ErrorCode::Unsupported,
            "this kind of recent list is not known",
        )),
    }
}

/// Albums that came into the library last.
async fn added(db: &Db, limit: u32) -> Result<Vec<RecentItem>, CoreError> {
    let page = LibraryRepo::new(db.clone())
        .albums(
            AlbumFilter::All,
            AlbumSort {
                by: AlbumSortKey::Added,
                descending: true,
            },
            0,
            limit,
        )
        .await?;
    Ok(page
        .items
        .into_iter()
        .map(|album| RecentItem {
            at: album.added_at,
            album: Some(album),
            track: None,
        })
        .collect())
}

/// The newest finished plays.
async fn played(db: &Db, limit: u32) -> Result<Vec<RecentItem>, CoreError> {
    let page = StateRepo::new(db.clone()).history(0, limit).await?;
    let ids: Vec<TrackId> = page.items.iter().map(|item| item.track).collect();
    let tracks = tracks_by_id(db, &ids).await?;
    Ok(page
        .items
        .into_iter()
        .filter_map(|item| {
            let track = tracks.get(&item.track)?.clone();
            Some(RecentItem {
                at: item.started_at,
                album: None,
                track: Some(track),
            })
        })
        .collect())
}

/// Plays of this month and day in earlier local years.
async fn on_this_day(cx: &EngineCx, db: &Db, limit: u32) -> Result<Vec<RecentItem>, CoreError> {
    let platform = cx.platform.clone();
    let now = cx.rt.unix_ms();
    let (today_year, today_month, today_day) = local_date(now, platform.utc_offset_min(now));
    let state = StateRepo::new(db.clone());
    let mut found = Vec::new();
    let mut offset = 0u32;
    while u32::try_from(found.len()).unwrap_or(u32::MAX) < limit {
        let page = state.history(offset, 500).await?;
        let total = page.total;
        let count = u32::try_from(page.items.len()).unwrap_or(u32::MAX);
        if count == 0 {
            break;
        }
        for item in page.items {
            let (year, month, day) = local_date(item.started_at, platform.utc_offset_min(item.started_at));
            if year < today_year && month == today_month && day == today_day {
                found.push(item);
                if u32::try_from(found.len()).unwrap_or(u32::MAX) >= limit {
                    break;
                }
            }
        }
        offset = offset.saturating_add(count);
        if offset >= total {
            break;
        }
    }
    let ids: Vec<TrackId> = found.iter().map(|item| item.track).collect();
    let tracks = tracks_by_id(db, &ids).await?;
    Ok(found
        .into_iter()
        .filter_map(|item| {
            let track = tracks.get(&item.track)?.clone();
            Some(RecentItem {
                at: item.started_at,
                album: None,
                track: Some(track),
            })
        })
        .collect())
}

async fn tracks_by_id(db: &Db, ids: &[TrackId]) -> Result<BTreeMap<TrackId, Track>, CoreError> {
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let library = LibraryRepo::new(db.clone());
    let mut unique = Vec::new();
    let mut seen = BTreeSet::new();
    for &id in ids {
        if seen.insert(id) {
            unique.push(id);
        }
    }
    let loaded = match library.tracks_by_ids(unique.clone()).await {
        Ok(tracks) => tracks,
        Err(error) if error.code == ErrorCode::NotFound => {
            let mut found = Vec::new();
            for id in unique {
                match library.track(id).await {
                    Ok(track) => found.push(track),
                    Err(error) if error.code == ErrorCode::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
            found
        }
        Err(error) => return Err(error),
    };
    Ok(loaded.into_iter().map(|track| (track.id, track)).collect())
}

fn local_date(at: UnixMs, offset_min: i32) -> (i32, i32, i32) {
    let local = at + i64::from(offset_min) * MINUTE_MS;
    let days = local.div_euclid(DAY_MS);
    civil_from_days(days)
}

fn civil_from_days(days: i64) -> (i32, i32, i32) {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year as i32, month as i32, day as i32)
}

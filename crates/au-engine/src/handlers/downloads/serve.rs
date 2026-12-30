//! Carrying out download intents, keeping the slice, and syncing the wishes that stay.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use au_contracts::engine::{
    DownloadIntent, DownloadItem, DownloadsSlice, NoticeLevel, PlayTarget, Quality, SettingKey,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, VersionId};
use au_library::offline::Offline;
use au_store::settings::SettingsRepo;
use serde_json::Value;
use tokio::sync::watch;

use super::songs::{self, Chosen};
use super::{Saved, Wish, lock, saved_key};
use crate::spine::{EngineCx, notice, unfilled};

pub(super) async fn serve_intent(
    cx: &EngineCx,
    offline: &Offline,
    repo: &SettingsRepo,
    saved: &mut Saved,
    tracks: &Mutex<BTreeMap<VersionId, TrackId>>,
    items: &watch::Receiver<Vec<DownloadItem>>,
    intent: DownloadIntent,
) -> Result<(), CoreError> {
    match intent {
        DownloadIntent::Add { what, quality } => {
            let selection = songs::choose_for(cx, &what, |_| false).await?;
            let mut changed = false;
            for wish in &mut saved.wishes {
                let before = wish.left_out.len();
                wish.left_out.retain(|track| !selection.covered.contains(track));
                if wish.left_out.len() != before {
                    changed = true;
                }
            }
            if is_wish(&what) {
                if let Some(index) = saved.wishes.iter().position(|wish| wish.what == what) {
                    let wish = &mut saved.wishes[index];
                    changed |= wish.quality != quality;
                    wish.quality = quality;
                } else {
                    saved.wishes.push(Wish {
                        what: what.clone(),
                        quality,
                        left_out: BTreeSet::new(),
                    });
                    changed = true;
                }
            }
            if changed {
                persist(repo, saved).await;
            }
            enqueue(offline, tracks, selection.chosen, quality);
            Ok(())
        }
        DownloadIntent::Cancel { version } => {
            offline.cancel(version);
            if saved.wishes.is_empty() {
                return Ok(());
            }
            let track = lock(tracks).get(&version).copied().or_else(|| {
                items
                    .borrow()
                    .iter()
                    .find(|item| item.version == version)
                    .map(|item| item.track)
            });
            let Some(track) = track else {
                return Ok(());
            };
            if exclude_tracks(cx, saved, &BTreeSet::from([track])).await {
                persist(repo, saved).await;
            }
            Ok(())
        }
        DownloadIntent::Remove { what } => {
            let target = match &what {
                PlayTarget::Tracks(ids) => ids.iter().copied().collect(),
                _ => match songs::covered(cx, &what).await {
                    Ok(covered) => covered,
                    Err(error) if error.code == ErrorCode::NotFound => BTreeSet::new(),
                    Err(error) => return Err(error),
                },
            };
            let before = saved.wishes.len();
            saved.wishes.retain(|wish| wish.what != what);
            let excluded = matches!(what, PlayTarget::Tracks(_)) && exclude_tracks(cx, saved, &target).await;
            if saved.wishes.len() != before || excluded {
                persist(repo, saved).await;
            }
            let versions: Vec<VersionId> = items
                .borrow()
                .iter()
                .filter(|item| target.contains(&item.track))
                .map(|item| item.version)
                .collect();
            if !versions.is_empty() {
                offline.remove(versions);
            }
            Ok(())
        }
        DownloadIntent::ClearPlaybackCache => {
            let memory = cx.state::<super::SongCache>().clear();
            let cleared = offline.clear_cache(cx.slices.playback.watch()).await? || memory;
            cx.notice(if cleared {
                notice(NoticeLevel::Success, "downloads.cache-cleared")
            } else {
                notice(NoticeLevel::Info, "downloads.cache-empty")
            });
            Ok(())
        }
        DownloadIntent::SetCacheLimit { bytes } => {
            let key = SettingKey::CacheLimitBytes;
            repo.set(key.clone(), Value::from(bytes)).await?;
            offline.set_cache_limit(bytes);
            let stored = repo.get(key.clone()).await?;
            cx.slices.settings.update(|settings| {
                let mut values = (*settings.values).clone();
                values.insert(key.clone(), stored);
                settings.values = Arc::new(values);
            });
            Ok(())
        }
        DownloadIntent::PauseAll => {
            offline.pause_all();
            if !saved.paused {
                saved.paused = true;
                persist(repo, saved).await;
            }
            Ok(())
        }
        DownloadIntent::ResumeAll => {
            offline.resume_all();
            if saved.paused {
                saved.paused = false;
                persist(repo, saved).await;
            }
            Ok(())
        }
        _ => unfilled(),
    }
}

async fn exclude_tracks(cx: &EngineCx, saved: &mut Saved, removed: &BTreeSet<TrackId>) -> bool {
    let mut changed = false;
    let mut kept = Vec::with_capacity(saved.wishes.len());
    for mut wish in std::mem::take(&mut saved.wishes) {
        match songs::covered(cx, &wish.what).await {
            Ok(covered) => {
                let before = wish.left_out.len();
                wish.left_out.extend(covered.intersection(removed).copied());
                if wish.left_out.len() != before {
                    changed = true;
                    if covered.is_subset(&wish.left_out) {
                        continue;
                    }
                }
            }
            Err(error) => {
                tracing::debug!(code = ?error.code, "a download wish could not be checked");
            }
        }
        kept.push(wish);
    }
    saved.wishes = kept;
    changed
}

fn enqueue(offline: &Offline, tracks: &Mutex<BTreeMap<VersionId, TrackId>>, chosen: Vec<Chosen>, quality: Quality) {
    if chosen.is_empty() {
        return;
    }
    let versions: Vec<VersionId> = {
        let mut map = lock(tracks);
        let mut versions = Vec::with_capacity(chosen.len());
        for item in chosen {
            map.insert(item.version, item.track);
            versions.push(item.version);
        }
        versions
    };
    offline.enqueue(versions, quality);
}

pub(super) async fn sync_wishes(
    cx: &EngineCx,
    offline: &Offline,
    repo: &SettingsRepo,
    saved: &mut Saved,
    tracks: &Mutex<BTreeMap<VersionId, TrackId>>,
) {
    if saved.wishes.is_empty() {
        return;
    }
    let wishes = saved.wishes.clone();
    let mut kept = Vec::with_capacity(wishes.len());
    let mut dropped = false;
    // Re-enqueuing existing rows retries failures and clears pauses, including low disk space.
    // Include newly enqueued tracks too, since overlapping wishes can precede the worker's update.
    let mut known: BTreeSet<_> = offline.items().borrow().iter().map(|item| item.track).collect();
    for wish in wishes {
        let skip = |track: &TrackId| wish.left_out.contains(track) || known.contains(track);
        match songs::choose_for(cx, &wish.what, skip).await {
            Ok(selection) => {
                if !selection.covered.is_empty() && selection.covered.iter().all(|track| wish.left_out.contains(track))
                {
                    dropped = true;
                    continue;
                }
                known.extend(selection.chosen.iter().map(|item| item.track));
                enqueue(offline, tracks, selection.chosen, wish.quality);
                kept.push(wish);
            }
            Err(error) if error.code == ErrorCode::NotFound => {
                tracing::debug!(code = ?error.code, "a download wish no longer names anything");
                dropped = true;
            }
            Err(error) => {
                tracing::debug!(code = ?error.code, "a download wish could not be read: {}", error.message);
                kept.push(wish);
            }
        }
    }
    if dropped {
        saved.wishes = kept;
        persist(repo, saved).await;
    }
}

fn is_wish(what: &PlayTarget) -> bool {
    matches!(
        what,
        PlayTarget::Album(_) | PlayTarget::Artist(_) | PlayTarget::Playlist(_)
    )
}

pub(super) fn remember_items(tracks: &Mutex<BTreeMap<VersionId, TrackId>>, items: &[DownloadItem]) {
    let mut map = lock(tracks);
    for item in items {
        map.insert(item.version, item.track);
    }
}

pub(super) fn stream_is_original(cx: &EngineCx, version: VersionId) -> bool {
    let playback = cx.slices.playback.get();
    !(playback.transcoded && playback.version == Some(version))
}

pub(super) fn publish(cx: &EngineCx, offline: &Offline, items: &watch::Receiver<Vec<DownloadItem>>) {
    let cache_bytes = offline
        .cache_bytes()
        .saturating_add(cx.state::<super::SongCache>().bytes());
    let cache_limit = offline.cache_limit();
    let free_bytes = offline.free_bytes();
    let paused = offline.paused();
    // Cache usage can change without a download event. Avoid copying every row on idle audits.
    let previous = cx.slices.downloads.get();
    let items = {
        let current = items.borrow();
        if previous.cache_bytes == cache_bytes
            && previous.cache_limit == cache_limit
            && previous.free_bytes == free_bytes
            && previous.paused == paused
            && previous.items == *current
        {
            return;
        }
        current.clone()
    };
    let used_bytes = items.iter().fold(0u64, |sum, item| sum.saturating_add(item.bytes_done));
    cx.slices.downloads.set(DownloadsSlice {
        items,
        used_bytes,
        cache_bytes,
        cache_limit,
        free_bytes,
        paused,
    });
}

async fn persist(repo: &SettingsRepo, saved: &Saved) {
    let value = match serde_json::to_value(saved) {
        Ok(value) => value,
        Err(error) => {
            tracing::warn!(%error, "the downloads state could not be saved");
            return;
        }
    };
    if let Err(error) = repo.set(saved_key(), value).await {
        tracing::warn!(code = ?error.code, "the downloads state could not be saved");
    }
}

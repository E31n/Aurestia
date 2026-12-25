//! Carrying out download intents, keeping the slice, and syncing the wishes that stay.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use au_contracts::engine::{DownloadIntent, DownloadItem, PlayTarget, Quality, SettingKey};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, VersionId};
use au_library::offline::Offline;
use au_store::settings::SettingsRepo;
use serde_json::Value;
use tokio::sync::watch;

use super::songs::{self, Chosen};
use super::{Saved, Wish, lock, saved_key};
use crate::spine::{EngineCx, unfilled};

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
            let chosen = songs::choose_for(cx, &what).await?;
            if is_wish(&what) {
                let mut changed = false;
                if let Some(wish) = saved.wishes.iter_mut().find(|wish| wish.what == what) {
                    if wish.quality != quality {
                        wish.quality = quality;
                        changed = true;
                    }
                } else {
                    saved.wishes.push(Wish {
                        what: what.clone(),
                        quality,
                    });
                    changed = true;
                }
                if changed {
                    persist(repo, saved).await;
                }
            }
            enqueue(offline, tracks, chosen, quality);
            Ok(())
        }
        DownloadIntent::Cancel { version } => {
            offline.cancel(version);
            Ok(())
        }
        DownloadIntent::Remove { what } => {
            let before = saved.wishes.len();
            saved.wishes.retain(|wish| wish.what != what);
            if saved.wishes.len() != before {
                persist(repo, saved).await;
            }
            let target: BTreeSet<TrackId> = match cx.library().expand(&what).await {
                Ok(entries) => entries.into_iter().map(|entry| entry.track).collect(),
                Err(error) if error.code == ErrorCode::NotFound => return Ok(()),
                Err(error) => return Err(error),
            };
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
    for wish in wishes {
        match songs::choose_for(cx, &wish.what).await {
            Ok(chosen) => {
                enqueue(offline, tracks, chosen, wish.quality);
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
    matches!(what, PlayTarget::Album(_) | PlayTarget::Artist(_) | PlayTarget::Playlist(_))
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

pub(super) fn publish(cx: &EngineCx, offline: &Offline, items: &mut watch::Receiver<Vec<DownloadItem>>) {
    let current = items.borrow_and_update().clone();
    let used_bytes = current
        .iter()
        .fold(0u64, |sum, item| sum.saturating_add(item.bytes_done));
    let cache_bytes = offline.cache_bytes();
    let cache_limit = offline.cache_limit();
    let free_bytes = offline.free_bytes();
    let paused = offline.paused();
    cx.slices.downloads.update(|slice| {
        slice.items = current;
        slice.used_bytes = used_bytes;
        slice.cache_bytes = cache_bytes;
        slice.cache_limit = cache_limit;
        slice.free_bytes = free_bytes;
        slice.paused = paused;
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

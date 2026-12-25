//! Finds missing covers online after the app starts and after each scan.

use std::sync::Arc;

use au_contracts::engine::{PlayStatus, PlaybackSlice, SettingsSlice};
use au_contracts::error::CoreError;
use au_contracts::platform::Network;
use au_contracts::rt::TaskHandle;
use au_net::cover_search::{CoverSearch, Found, Wanted};
use au_store::db::Db;
use au_store::media::{MediaRepo, MissingCover};
use tokio::sync::{mpsc, watch};

use crate::spine::{EngineCx, Event};

/// Wait this long after the app starts or a scan ends, so a busy startup settles first.
const SETTLE_MS: u64 = 5_000;

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    let db = cx.db().ok()?.clone();
    let net = Arc::clone(cx.net().ok()?);
    let events = cx.listen();
    let search = CoverSearch::new(net);
    Some(cx.spawn(run(cx.clone(), db, search, events)))
}

async fn run(cx: EngineCx, db: Db, search: CoverSearch, mut events: mpsc::UnboundedReceiver<Event>) {
    let mut settings = cx.slices.settings.watch();
    let mut playback = cx.slices.playback.watch();
    let mut library = cx.slices.library.watch();
    let mut revision = library.borrow_and_update().revision;
    let mut due = Some(cx.rt.mono_ms().saturating_add(SETTLE_MS));
    loop {
        let now = cx.rt.mono_ms();
        if let Some(at) = due
            && now >= at
        {
            due = None;
            if allowed(&cx) {
                let sweeping = sweep(&cx, &db, &search, &mut settings, &mut playback);
                tokio::select! {
                    biased;
                    () = cx.stopping() => return,
                    () = sweeping => {}
                }
            }
            continue;
        }
        let wait = due.map(|at| at.saturating_sub(now));
        tokio::select! {
            biased;
            () = cx.stopping() => return,
            () = sleep_until(&cx, wait) => {}
            Some(event) = events.recv() => {
                if matches!(event, Event::ScanFinished { .. }) {
                    due = Some(cx.rt.mono_ms().saturating_add(SETTLE_MS));
                }
            }
            Ok(()) = settings.changed() => {
                let _ = settings.borrow_and_update();
                if allowed(&cx) {
                    schedule(&mut due, cx.rt.mono_ms());
                } else {
                    due = None;
                }
            }
            Ok(()) = library.changed() => {
                let newest = library.borrow_and_update().revision;
                if newest != revision {
                    revision = newest;
                    if allowed(&cx) {
                        schedule(&mut due, cx.rt.mono_ms());
                    }
                }
            }
        }
    }
}

fn schedule(due: &mut Option<u64>, now: u64) {
    let at = now.saturating_add(SETTLE_MS);
    *due = Some(due.map_or(at, |old| old.min(at)));
}

async fn sleep_until(cx: &EngineCx, wait: Option<u64>) {
    match wait {
        Some(ms) => cx.rt.sleep_ms(ms).await,
        None => std::future::pending::<()>().await,
    }
}

fn allowed(cx: &EngineCx) -> bool {
    let settings = cx.slices.settings.get();
    if !settings.covers_online() || settings.privacy_offline_only() {
        return false;
    }
    *cx.platform.network().borrow() != Network::Offline
}

async fn sweep(
    cx: &EngineCx,
    db: &Db,
    search: &CoverSearch,
    settings: &mut watch::Receiver<Arc<SettingsSlice>>,
    playback: &mut watch::Receiver<Arc<PlaybackSlice>>,
) {
    let repo = MediaRepo::new(db.clone());
    let mut missing = match repo.albums_without_cover(cx.rt.unix_ms()).await {
        Ok(list) => list,
        Err(error) => {
            tracing::warn!(code = ?error.code, "missing covers could not be read");
            return;
        }
    };
    if missing.is_empty() {
        return;
    }
    prioritize_playing(cx, &mut missing);
    for cover in missing {
        if !allowed(cx) || !wait_ready(cx, playback).await {
            return;
        }
        let wanted = Wanted {
            artist: cover.artist.clone(),
            album: cover.album_title.clone(),
            title: cover.title.clone(),
            year: cover.year,
            mbid: cover.mbid.clone(),
            duration_ms: cover.duration_ms,
        };
        let Some(outcome) = lookup(cx, search, &wanted, settings, playback).await else {
            return;
        };
        match outcome {
            Ok(Some(found)) => {
                let now = cx.rt.unix_ms();
                match repo.save_found_cover(&cover.match_key, &found.url, now).await {
                    Ok(_) => cx.slices.library.update(|slice| slice.revision += 1),
                    Err(error) => {
                        tracing::warn!(code = ?error.code, "a found cover could not be saved");
                        return;
                    }
                }
            }
            Ok(None) => {
                let now = cx.rt.unix_ms();
                if let Err(error) = repo.mark_cover_not_found(&cover.match_key, now).await {
                    tracing::warn!(code = ?error.code, "a missing cover could not be remembered");
                }
            }
            Err(error) => {
                tracing::debug!(code = ?error.code, "cover search stopped for now");
                return;
            }
        }
    }
}

async fn lookup(
    cx: &EngineCx,
    search: &CoverSearch,
    wanted: &Wanted,
    settings: &mut watch::Receiver<Arc<SettingsSlice>>,
    playback: &mut watch::Receiver<Arc<PlaybackSlice>>,
) -> Option<Result<Option<Found>, CoreError>> {
    loop {
        let finding = search.find(wanted);
        tokio::pin!(finding);
        let outcome = tokio::select! {
            biased;
            () = cx.stopping() => return None,
            result = &mut finding => Some(result),
            _ = wait_disabled(cx, settings) => None,
            _ = wait_loading(playback) => None,
        };
        match outcome {
            Some(result) => return Some(result),
            None => {
                if !allowed(cx) || !wait_ready(cx, playback).await {
                    return None;
                }
            }
        }
    }
}

async fn wait_disabled(cx: &EngineCx, settings: &mut watch::Receiver<Arc<SettingsSlice>>) {
    loop {
        if !allowed(cx) {
            return;
        }
        if settings.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
        let _ = settings.borrow_and_update();
    }
}

async fn wait_loading(playback: &mut watch::Receiver<Arc<PlaybackSlice>>) {
    loop {
        if playback.borrow_and_update().status == PlayStatus::Loading {
            return;
        }
        if playback.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

async fn wait_ready(cx: &EngineCx, playback: &mut watch::Receiver<Arc<PlaybackSlice>>) -> bool {
    loop {
        if playback.borrow_and_update().status != PlayStatus::Loading {
            return true;
        }
        tokio::select! {
            biased;
            () = cx.stopping() => return false,
            result = playback.changed() => {
                if result.is_err() {
                    return false;
                }
            }
        }
    }
}

fn prioritize_playing(cx: &EngineCx, missing: &mut Vec<MissingCover>) {
    let Some(track) = cx.slices.playback.get().track.clone() else {
        return;
    };
    let index = missing.iter().position(|cover| {
        cover
            .album
            .is_some_and(|album| track.album.as_ref().is_some_and(|playing| playing.id == album))
            || cover.track == Some(track.id)
    });
    if let Some(index) = index {
        let playing = missing.remove(index);
        missing.insert(0, playing);
    }
}

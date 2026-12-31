//! Finds missing covers online after the app starts, after each scan, and for Discord presence.

use std::sync::Arc;

use au_contracts::engine::{PlayStatus, PlaybackSlice, SettingsSlice};
use au_contracts::error::CoreError;
use au_contracts::ids::{TrackId, UnixMs};
use au_contracts::platform::Network;
use au_contracts::rt::TaskHandle;
use au_net::cover_search::{CoverSearch, Found, Wanted};
use au_store::db::Db;
use au_store::media::{FOUND_COVER_TTL_MS, MediaRepo, MissingCover};
use tokio::sync::{Mutex, mpsc, watch};
use url::Url;

use crate::spine::{EngineCx, Event};

/// Wait this long after the app starts or a scan ends, so a busy startup settles first.
const SETTLE_MS: u64 = 5_000;

/// Serializes individual online lookups so the background sweep and Discord presence
/// never duplicate the same request.
#[derive(Default)]
struct SearchLock(Mutex<()>);

enum Cached {
    Hit(String),
    Miss,
    Stale,
}

enum Saved {
    Url(String),
    Miss,
    Stop,
}

// MSR publishes static cover files in a date directory with a hex filename.
// Never forward arbitrary plugin URLs, query strings or local source addresses.
fn public_msr_cover(key: &str) -> bool {
    let Some((date, file)) = key
        .strip_prefix("https://web.hycdn.cn/siren/pic/")
        .and_then(|p| p.split_once('/'))
    else {
        return false;
    };
    let Some((name, ext)) = file.split_once('.') else {
        return false;
    };
    date.len() == 8
        && date.bytes().all(|b| b.is_ascii_digit())
        && name.len() == 32
        && name.bytes().all(|b| b.is_ascii_hexdigit())
        && matches!(ext, "jpg" | "png" | "jpeg" | "webp")
}

/// Prefer the public original over a potentially unrelated search match or a cached miss.
pub async fn playing_cover_url(cx: &EngineCx, track: TrackId) -> Option<String> {
    if !discord_allowed(cx) {
        return None;
    }
    let db = cx.db().ok()?.clone();
    let repo = MediaRepo::new(db);
    if let Ok(Some(key)) = repo.plugin_cover_key(track, "monster-siren").await
        && public_msr_cover(&key)
    {
        return discord_allowed(cx).then_some(key);
    }
    let (target, _) = repo.track_cover_target(track).await.ok()??;
    match cached_outcome(&repo, &target.match_key, cx.rt.unix_ms()).await? {
        Cached::Hit(url) => return Some(url),
        Cached::Miss => return None,
        Cached::Stale => {}
    }
    if !discord_search_allowed(cx) {
        return None;
    }
    let net = Arc::clone(cx.net().ok()?);
    let search = CoverSearch::new(net);
    let lock = cx.state::<SearchLock>();
    let _guard = tokio::select! {
        biased;
        () = cx.stopping() => return None,
        guard = lock.0.lock() => guard,
    };
    match cached_outcome(&repo, &target.match_key, cx.rt.unix_ms()).await? {
        Cached::Hit(url) => return Some(url),
        Cached::Miss => return None,
        Cached::Stale => {}
    }
    if !discord_search_allowed(cx) {
        return None;
    }
    let wanted = wanted_for(&target);
    let outcome = tokio::select! {
        biased;
        () = cx.stopping() => return None,
        result = search.find(&wanted) => result,
    };
    match save_outcome(cx, &repo, &target.match_key, outcome).await {
        Saved::Url(url) => Some(url),
        Saved::Miss | Saved::Stop => None,
    }
}

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    let db = cx.db().ok()?.clone();
    let net = Arc::clone(cx.net().ok()?);
    let events = cx.listen();
    let search = CoverSearch::new(net);
    Some(cx.spawn(run(cx.clone(), db, search, events)))
}

async fn run(cx: EngineCx, db: Db, search: CoverSearch, events: mpsc::UnboundedReceiver<Event>) {
    // A new play waits at most for the current lookup to release SearchLock,
    // even during a long initial sweep. Both readers recheck the shared cache.
    tokio::select! {
        () = cx.stopping() => {},
        () = follow_playing(&cx, &db, &search) => {},
        () = background(cx.clone(), db.clone(), &search, events) => {},
    }
}

async fn follow_playing(cx: &EngineCx, db: &Db, search: &CoverSearch) {
    let mut started = cx.slices.playback.watch();
    let mut playback = started.clone();
    let mut settings = cx.slices.settings.watch();
    let mut checked = None;
    loop {
        let slice = started.borrow_and_update().clone();
        if slice.status == PlayStatus::Playing
            && let Some(track) = slice.track.as_ref().filter(|track| track.cover.is_none())
            && checked != Some((slice.play, track.id))
            && allowed(cx)
        {
            checked = Some((slice.play, track.id));
            sweep(cx, db, search, &mut settings, &mut playback, checked).await;
        }
        if started.changed().await.is_err() {
            return;
        }
    }
}

async fn background(cx: EngineCx, db: Db, search: &CoverSearch, mut events: mpsc::UnboundedReceiver<Event>) {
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
                let sweeping = sweep(&cx, &db, search, &mut settings, &mut playback, None);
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

fn discord_allowed(cx: &EngineCx) -> bool {
    let settings = cx.slices.settings.get();
    settings.discord_presence() && !settings.privacy_offline_only()
}

fn discord_search_allowed(cx: &EngineCx) -> bool {
    discord_allowed(cx) && allowed(cx)
}

fn wanted_for(cover: &MissingCover) -> Wanted {
    Wanted {
        artist: cover.artist.clone(),
        album: cover.album_title.clone(),
        title: cover.title.clone(),
        year: cover.year,
        mbid: cover.mbid.clone(),
        duration_ms: cover.duration_ms,
    }
}

fn valid_https_url(link: &str) -> bool {
    Url::parse(link).is_ok_and(|url| url.scheme() == "https" && url.host_str().is_some())
}

async fn cached_outcome(repo: &MediaRepo, match_key: &str, now: UnixMs) -> Option<Cached> {
    let found = repo.found_cover(match_key).await.ok()?;
    let Some(found) = found else {
        return Some(Cached::Stale);
    };
    if let Some(url) = found.url {
        return Some(if valid_https_url(&url) {
            Cached::Hit(url)
        } else {
            Cached::Stale
        });
    }
    Some(if found.searched_at > now.saturating_sub(FOUND_COVER_TTL_MS) {
        Cached::Miss
    } else {
        Cached::Stale
    })
}

async fn save_outcome(
    cx: &EngineCx,
    repo: &MediaRepo,
    match_key: &str,
    outcome: Result<Option<Found>, CoreError>,
) -> Saved {
    match outcome {
        Ok(Some(found)) => {
            if !valid_https_url(&found.url) {
                return Saved::Miss;
            }
            let now = cx.rt.unix_ms();
            match repo.save_found_cover(match_key, &found.url, now).await {
                Ok(_) => {
                    cx.slices.library.update(|slice| slice.revision += 1);
                    Saved::Url(found.url)
                }
                Err(error) => {
                    tracing::warn!(code = ?error.code, "a found cover could not be saved");
                    Saved::Stop
                }
            }
        }
        Ok(None) => {
            let now = cx.rt.unix_ms();
            if let Err(error) = repo.mark_cover_not_found(match_key, now).await {
                tracing::warn!(code = ?error.code, "a missing cover could not be remembered");
            }
            Saved::Miss
        }
        Err(error) => {
            tracing::debug!(code = ?error.code, "cover search stopped for now");
            Saved::Stop
        }
    }
}

async fn sweep(
    cx: &EngineCx,
    db: &Db,
    search: &CoverSearch,
    settings: &mut watch::Receiver<Arc<SettingsSlice>>,
    playback: &mut watch::Receiver<Arc<PlaybackSlice>>,
    current: Option<(u64, TrackId)>,
) {
    let repo = MediaRepo::new(db.clone());
    let missing = if let Some((_, track)) = current {
        let Ok(Some((target, true))) = repo.track_cover_target(track).await else {
            return;
        };
        vec![target]
    } else {
        let mut list = match repo.albums_without_cover(cx.rt.unix_ms()).await {
            Ok(list) => list,
            Err(error) => {
                tracing::warn!(code = ?error.code, "missing covers could not be read");
                return;
            }
        };
        prioritize_playing(cx, &mut list);
        list
    };
    for cover in missing {
        let wanted = wanted_for(&cover);
        let outcome = loop {
            if !allowed(cx) || !wait_ready(cx, playback).await {
                return;
            }
            let lock = cx.state::<SearchLock>();
            let _guard = tokio::select! {
                biased;
                () = cx.stopping() => return,
                guard = lock.0.lock() => guard,
            };
            if !allowed(cx) {
                return;
            }
            if matches!(
                cached_outcome(&repo, &cover.match_key, cx.rt.unix_ms()).await,
                Some(Cached::Hit(_) | Cached::Miss)
            ) {
                break None;
            }
            if let Some((play, track)) = current {
                let now = playback.borrow();
                if now.play != play || !now.track.as_ref().is_some_and(|t| t.id == track && t.cover.is_none()) {
                    return;
                }
            }
            let finding = search.find(&wanted);
            tokio::pin!(finding);
            let step = tokio::select! {
                biased;
                () = cx.stopping() => return,
                result = &mut finding => Some(result),
                _ = wait_disabled(cx, settings) => None,
                _ = wait_loading(playback) => None,
            };
            if let Some(result) = step {
                break Some(save_outcome(cx, &repo, &cover.match_key, result).await);
            }
            // Drop the lock before waiting for playback to leave `Loading`.
        };
        if matches!(outcome, Some(Saved::Stop)) {
            return;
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

//! Downloads and the playback cache.

mod serve;
mod songs;
#[cfg(not(target_family = "wasm"))]
mod tags;

use std::collections::{BTreeMap, BTreeSet};
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_audio::bytes::{CacheSlot, CacheWindow, SongCache};
use au_contracts::engine::{DownloadIntent, PlayTarget, Quality, SettingKey, SettingsSlice};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, VersionId};
use au_contracts::platform::Network;
use au_contracts::provider::{Providers, StreamSource};
use au_contracts::rt::TaskHandle;
use au_library::offline::{Limits, Offline, OfflineConfig, TagHook};
use au_store::settings::SettingsRepo;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, watch};

use crate::spine::{EngineCx, Event, Hold};

/// The open settings key where the download wishes and PauseAll are kept.
const SAVE_KEY: &str = "engine.downloads";
/// At most two updates of the slice per second.
const PUBLISH_EVERY_MS: u64 = 500;

fn saved_key() -> SettingKey {
    SettingKey::Ui(SAVE_KEY.into())
}

type Reply = oneshot::Sender<Result<(), CoreError>>;
type Request = (DownloadIntent, Reply);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    #[serde(default)]
    wishes: Vec<Wish>,
    #[serde(default)]
    paused: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wish {
    what: PlayTarget,
    quality: Quality,
    /// Songs of this wish the user cancelled; a later `Add` covering them takes them out again.
    #[serde(default)]
    left_out: BTreeSet<TrackId>,
}

struct Shared {
    offline: Mutex<Option<Offline>>,
    tracks: Arc<Mutex<BTreeMap<VersionId, TrackId>>>,
    opened: watch::Sender<bool>,
    to: mpsc::UnboundedSender<Request>,
    from: Mutex<Option<mpsc::UnboundedReceiver<Request>>>,
}

impl Default for Shared {
    fn default() -> Self {
        let (to, from) = mpsc::unbounded_channel();
        Self {
            offline: Mutex::new(None),
            tracks: Arc::default(),
            opened: watch::Sender::new(false),
            to,
            from: Mutex::new(Some(from)),
        }
    }
}

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    let shared = cx.state::<Shared>();
    if cx.db().is_err() || cx.net().is_err() {
        let _ = lock(&shared.from).take();
        shared.opened.send_replace(true);
        return None;
    }
    let Some(inbox) = lock(&shared.from).take() else {
        shared.opened.send_replace(true);
        return None;
    };
    let events = cx.listen();
    let hold = cx.hold();
    Some(cx.spawn(run(cx.clone(), shared, inbox, events, hold)))
}

pub(crate) async fn handle(cx: &EngineCx, intent: DownloadIntent) -> Result<(), CoreError> {
    if cx.db().is_err() || cx.net().is_err() {
        return Err(CoreError::new(ErrorCode::Unsupported, "downloads are not available"));
    }
    let shared = cx.state::<Shared>();
    let (reply, answer) = oneshot::channel();
    shared
        .to
        .send((intent, reply))
        .map_err(|_| CoreError::new(ErrorCode::Internal, "the downloads worker has stopped"))?;
    answer
        .await
        .map_err(|_| CoreError::new(ErrorCode::Internal, "the downloads worker has stopped"))?
}

/// Register tokens before the backend opens them, even for an immediate cache hit.
pub(crate) fn follow(cx: &EngineCx, window: CacheWindow) {
    let cache = cx.state::<SongCache>();
    cache.follow(window);
    let shared = cx.state::<Shared>();
    if let Some(offline) = lock(&shared.offline).as_ref()
        && let Some(window) = cache.disk_window()
    {
        offline.retain_cache(window);
    }
}

/// A download or a copy in the cache. The player asks through `EngineCx::local` before it asks a source. `None`: there
/// is neither.
pub(crate) async fn local(cx: &EngineCx, version: VersionId) -> Option<StreamSource> {
    if cx.db().is_err() || cx.net().is_err() {
        return None;
    }
    let shared = cx.state::<Shared>();
    if !*shared.opened.borrow() {
        let mut opened = shared.opened.subscribe();
        if opened.wait_for(|open| *open).await.is_err() {
            return None;
        }
    }
    let offline = lock(&shared.offline).clone()?;
    offline.ready().await;
    cached(cx, &offline, version)
}

fn cached(cx: &EngineCx, offline: &Offline, version: VersionId) -> Option<StreamSource> {
    let cache = cx.state::<SongCache>();
    if cache.in_memory() {
        offline
            .download_path(version)
            .map(|path| StreamSource::File { path })
            .or_else(|| cache.source(version))
    } else {
        offline.local_path(version).map(|path| StreamSource::File { path })
    }
}

/// Manual Next can reuse a resolved URL under a fresh token. Its preload
/// may have completed since resolution, so prefer the completed bytes.
pub(crate) fn prepared(cx: &EngineCx, slot: CacheSlot) -> Option<StreamSource> {
    let shared = cx.state::<Shared>();
    let offline = lock(&shared.offline).clone()?;
    cached(cx, &offline, slot.version)
}

async fn run(
    cx: EngineCx,
    shared: Arc<Shared>,
    mut inbox: mpsc::UnboundedReceiver<Request>,
    mut events: mpsc::UnboundedReceiver<Event>,
    hold: Hold,
) {
    let Some(db) = cx.db().ok().cloned() else {
        shared.opened.send_replace(true);
        drop(hold);
        return;
    };
    let Some(net) = cx.net().ok().cloned() else {
        shared.opened.send_replace(true);
        drop(hold);
        return;
    };
    let repo = SettingsRepo::new(db.clone());
    let mut saved = match repo.get(saved_key()).await {
        Ok(value) => serde_json::from_value::<Saved>(value).unwrap_or_default(),
        Err(error) => {
            tracing::warn!(code = ?error.code, "the downloads state could not be read");
            Saved::default()
        }
    };
    // Settings may still be loading when this module starts; read the values once so the first resumed download
    // already has the limits they name. Changes after that come from `SettingsSlice`.
    let fallback = cx.slices.settings.get();
    let cache_limit = setting(&repo, SettingKey::CacheLimitBytes, fallback.cache_limit_bytes()).await;
    let cache = cx.state::<SongCache>();
    let memory = !cfg!(any(target_family = "wasm", target_os = "android"))
        && setting(
            &repo,
            SettingKey::Ui(SettingsSlice::SONG_MEMORY.into()),
            fallback.songs_in_memory(),
        )
        .await;
    cache.configure(memory, cache_limit);
    let metered = setting(&repo, SettingKey::DownloadsMetered, fallback.downloads_metered()).await;
    let folder = setting(&repo, SettingKey::DownloadsFolder, String::new()).await;
    let mut dirs = cx.platform.dirs();
    if !folder.trim().is_empty() {
        dirs.data = folder;
    }
    let limits = Limits {
        cache_bytes: cache_limit,
        reserve_bytes: Limits::RESERVE_BYTES,
        metered_downloads: metered,
        free_bytes: None,
    };
    let mut platform_network = cx.platform.network();
    let current_network = *platform_network.borrow_and_update();
    // Offline until the loaded entries have been named to the tag hook, so a resumed download cannot overtake it.
    let (network_tx, network_rx) = watch::channel(Network::Offline);
    let providers: Arc<dyn Providers> = cx.providers.clone();
    #[cfg(not(target_family = "wasm"))]
    let tags: Option<Arc<dyn TagHook>> = Some(Arc::new(tags::Hook::new(cx.clone(), shared.tracks.clone())));
    #[cfg(target_family = "wasm")]
    let tags: Option<Arc<dyn TagHook>> = None;
    let offline = Offline::new(OfflineConfig {
        db: db.clone(),
        rt: cx.rt.clone(),
        net,
        files: cx.files.clone(),
        providers,
        network: network_rx,
        dirs,
        limits,
        tags,
    });
    if saved.paused {
        offline.pause_all();
    }
    let mut items_rx = offline.items();
    offline.ready().await;
    if let Some(window) = cache.disk_window() {
        offline.retain_cache(window);
    }
    {
        let current = items_rx.borrow().clone();
        serve::remember_items(&shared.tracks, &current);
        *lock(&shared.offline) = Some(offline.clone());
    }
    shared.opened.send_replace(true);
    drop(hold);
    let _ = network_tx.send(current_network);

    let mut settings_rx = cx.slices.settings.watch();
    let _ = settings_rx.borrow_and_update();
    let mut seen_settings = (cache_limit, metered, memory);
    let mut library_rx = cx.slices.library.watch();
    let mut revision = library_rx.borrow_and_update().revision;
    let mut sources_rx = cx.slices.sources.watch();
    let _ = sources_rx.borrow_and_update();
    let mut items_alive = true;
    let mut settings_alive = true;
    let mut library_alive = true;
    let mut sources_alive = true;
    let mut network_alive = true;
    let mut last_publish: Option<u64> = None;
    let mut dirty = true;
    let mut audit_at = cx.rt.mono_ms().saturating_add(PUBLISH_EVERY_MS);
    let mut stopping = pin!(cx.stopping());

    serve::sync_wishes(&cx, &offline, &repo, &mut saved, &shared.tracks).await;

    loop {
        let now = cx.rt.mono_ms();
        if audit_at <= now {
            audit_at = now.saturating_add(PUBLISH_EVERY_MS);
            dirty = true;
        }
        if dirty && last_publish.is_none_or(|at| now.saturating_sub(at) >= PUBLISH_EVERY_MS) {
            serve::publish(&cx, &offline, &mut items_rx);
            dirty = false;
            last_publish = Some(now);
        }
        let deadline = if dirty {
            last_publish.map_or(now, |at| at.saturating_add(PUBLISH_EVERY_MS))
        } else {
            audit_at
        };
        let wait_ms = deadline.saturating_sub(cx.rt.mono_ms());
        let wake = tokio::select! {
            biased;
            () = &mut stopping => Wake::Stop,
            request = inbox.recv() => match request {
                Some(request) => Wake::Request(request),
                None => Wake::Stop,
            },
            event = events.recv() => match event {
                Some(event) => Wake::Event(event),
                None => Wake::Stop,
            },
            result = items_rx.changed(), if items_alive => {
                if result.is_ok() {
                    items_rx.borrow_and_update();
                    Wake::Items
                } else {
                    items_alive = false;
                    Wake::Idle
                }
            }
            result = settings_rx.changed(), if settings_alive => {
                if result.is_ok() {
                    let slice = settings_rx.borrow_and_update();
                    Wake::Settings(Some((slice.cache_limit_bytes(), slice.downloads_metered(), slice.songs_in_memory())))
                } else {
                    settings_alive = false;
                    Wake::Idle
                }
            }
            result = library_rx.changed(), if library_alive => {
                if result.is_ok() {
                    Wake::Library(Some(library_rx.borrow_and_update().revision))
                } else {
                    library_alive = false;
                    Wake::Idle
                }
            }
            result = sources_rx.changed(), if sources_alive => {
                if result.is_ok() {
                    sources_rx.borrow_and_update();
                    Wake::Sources
                } else {
                    sources_alive = false;
                    Wake::Idle
                }
            }
            result = platform_network.changed(), if network_alive => {
                if result.is_ok() {
                    Wake::Network(*platform_network.borrow_and_update())
                } else {
                    network_alive = false;
                    Wake::Idle
                }
            }
            () = cx.rt.sleep_ms(wait_ms) => Wake::Idle,
        };
        match wake {
            Wake::Stop => break,
            Wake::Request((intent, reply)) => {
                if matches!(&intent, DownloadIntent::ResumeAll) {
                    let current = *cx.platform.network().borrow();
                    let _ = network_tx.send(current);
                }
                let result =
                    serve::serve_intent(&cx, &offline, &repo, &mut saved, &shared.tracks, &items_rx, intent).await;
                let _ = reply.send(result);
                dirty = true;
            }
            Wake::Event(event) => match event {
                Event::ScanFinished { .. } => {
                    serve::sync_wishes(&cx, &offline, &repo, &mut saved, &shared.tracks).await;
                    dirty = true;
                }
                Event::StreamStored { version, path } => {
                    if !cache.in_memory() && serve::stream_is_original(&cx, version) {
                        offline.offer_cache(version, path);
                    }
                    dirty = true;
                }
                _ => {}
            },
            Wake::Items => {
                let current = items_rx.borrow().clone();
                serve::remember_items(&shared.tracks, &current);
                dirty = true;
            }
            Wake::Settings(Some(next)) => {
                if next != seen_settings {
                    cache.configure(next.2, next.0);
                    if let Some(window) = cache.disk_window() {
                        offline.retain_cache(window);
                    }
                    offline.set_cache_limit(next.0);
                    offline.set_metered_downloads(next.1);
                    seen_settings = next;
                    dirty = true;
                }
            }
            Wake::Library(Some(next)) => {
                if next != revision {
                    revision = next;
                    if !saved.wishes.is_empty() {
                        serve::sync_wishes(&cx, &offline, &repo, &mut saved, &shared.tracks).await;
                    }
                    dirty = true;
                }
            }
            Wake::Sources => {
                if !saved.wishes.is_empty() {
                    serve::sync_wishes(&cx, &offline, &repo, &mut saved, &shared.tracks).await;
                }
                dirty = true;
            }
            Wake::Network(network) => {
                let _ = network_tx.send(network);
            }
            Wake::Settings(None) | Wake::Library(None) | Wake::Idle => {}
        }
    }
}

enum Wake {
    Stop,
    Request(Request),
    Event(Event),
    Items,
    Settings(Option<(u64, bool, bool)>),
    Library(Option<u64>),
    Sources,
    Network(Network),
    Idle,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Straight from the store: the slice of the settings may still be empty when the downloads start.
async fn setting<T: DeserializeOwned>(repo: &SettingsRepo, key: SettingKey, fallback: T) -> T {
    match repo.get(key).await {
        Ok(value) => serde_json::from_value(value).unwrap_or(fallback),
        Err(_) => fallback,
    }
}

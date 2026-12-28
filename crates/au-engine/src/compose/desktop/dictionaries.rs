//! Desktop Japanese dictionaries. Installation and selection are independent.
mod archive;

use super::packs::Packs;
use crate::compose::readings::Embedded;
use crate::spine::EngineCx;
use archive::unpack;
use au_contracts::engine::{SettingKey, SettingsIntent};
use au_contracts::error::ErrorCode;
use au_contracts::library::DictionaryAction as Action;
use au_contracts::lyrics::LyricLayers;
use au_contracts::platform::Service;
use au_contracts::rt::{BoxFut, Runtime};
use au_lyrics::ja::{DictSource, Japanese};
use au_net::http::{Net, Request};
use au_platform::paths::Paths;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::{oneshot, watch};

pub(super) struct Pack {
    pub local: PathBuf,
    pub remote: Option<url::Url>,
    pub bytes: u64,
    pub hash: String,
}

struct Pin {
    name: &'static str,
    url: &'static str,
    bytes: u64,
    hash: &'static str,
}

const PINS: [Pin; 2] = [
    Pin {
        name: "IPADIC",
        url: "https://github.com/lindera/lindera/releases/download/v7.4.2/lindera-ipadic-7.4.2.zip",
        bytes: 10_519_913,
        hash: "351e03fb1b03381e61c44166dfb1b6b496c016a69d8c261b2cfe19d3a30b6446",
    },
    Pin {
        name: "SudachiDict",
        url: "https://github.com/lindera/lindera/releases/download/v7.4.3/lindera-sudachidict-7.4.3.zip",
        bytes: 131_412_463,
        hash: "de4a39b078110b337a5e43ec021dbc5cbbb53e6ae7770efc75f931fd0439fe3b",
    },
];

const DISK: ErrorCode = ErrorCode::StorageFull;
const BAD: ErrorCode = ErrorCode::Corrupt;
const CANCELLED: ErrorCode = ErrorCode::Cancelled;

#[derive(Default)]
struct State {
    installed: [bool; 2],
    active: Option<usize>,
    generation: u64,
}

pub struct Dictionaries {
    root: PathBuf,
    net: Arc<Net>,
    rt: Arc<dyn Runtime>,
    engine: OnceLock<EngineCx>,
    ipadic: Option<Pack>,
    local_ipadic: bool,
    reader: Arc<Embedded>,
    state: Mutex<State>,
    serial: tokio::sync::Mutex<()>,
    cancel: watch::Sender<u64>,
}

impl Dictionaries {
    pub(super) async fn open(
        paths: &Paths,
        net: Arc<Net>,
        rt: Arc<dyn Runtime>,
        reader: Arc<Embedded>,
        packs: Arc<Packs>,
    ) -> Arc<Self> {
        let root = if cfg!(windows) {
            paths.cache.parent().unwrap_or(&paths.data).join("dictionaries")
        } else {
            paths.data.join("dictionaries")
        };
        // Preserve a previously installed pack without selecting it on first use.
        if !root.join(PINS[0].hash).exists()
            && let Some(old) = packs.items().find(|item| item.0 == "ja").and_then(|item| item.3)
            && fs::create_dir_all(&root).is_ok()
        {
            let _ = fs::rename(old, root.join(PINS[0].hash));
        }
        let installed = PINS
            .each_ref()
            .map(|pin| root.join(pin.hash).join(".complete").is_file());
        let choice = fs::read_to_string(root.join("selected")).unwrap_or_default();
        let mut active = PINS.iter().position(|pin| pin.name == choice).filter(|i| installed[*i]);
        if let Some(i) = active {
            let path = root.join(PINS[i].hash);
            let loaded = tokio::task::spawn_blocking(move || Japanese::load(DictSource::Directory(path))).await;
            if let Ok(Ok(language)) = loaded {
                reader.select(Some(Arc::new(language)));
            } else {
                active = None;
            }
        }
        let ipadic = packs.ipadic();
        // A button advertised as a local install must never fall back to a download
        // if a removable drive or distribution archive disappears after startup.
        let local_ipadic = ipadic.as_ref().is_some_and(|pack| pack.local.is_file());
        Arc::new(Self {
            root,
            net,
            rt,
            reader,
            engine: OnceLock::new(),
            ipadic,
            local_ipadic,
            state: Mutex::new(State {
                installed,
                active,
                generation: 0,
            }),
            serial: Default::default(),
            cancel: watch::channel(0).0,
        })
    }

    pub(super) fn connect(self: &Arc<Self>, engine: EngineCx) {
        let _ = self.engine.set(engine);
        // Resume an interrupted refresh. A missing selection is never taken
        // as a request to install or activate anything.
        let active = self.state().active;
        let indexed = fs::read_to_string(self.root.join("indexed")).ok();
        if indexed.as_deref() != Some(index_key(active)) && self.root.exists() {
            let owner = self.clone();
            self.rt
                .spawn(
                    "dictionary-index",
                    Box::pin(async move {
                        let _guard = owner.serial.lock().await;
                        let current = owner.state().active;
                        if let Err(code) = owner.reindex(current).await {
                            tracing::warn!(?code, "cannot update dictionary readings");
                        }
                    }),
                )
                .detach();
        }
    }

    async fn reindex(&self, active: Option<usize>) -> Result<(), ErrorCode> {
        let Some(cx) = self.engine.get() else { return Ok(()) };
        let Ok(db) = cx.db() else { return Ok(()) };
        let search = crate::query::search_repo(cx).map_err(|e| e.code)?;
        au_store::library::LibraryRepo::new(db.clone())
            .refresh_readings(self.reader.clone(), &search)
            .await
            .map_err(|_| ErrorCode::Internal)?;
        cx.slices.library.update(|slice| slice.revision += 1);
        fs::write(self.root.join("indexed"), index_key(active)).map_err(|_| DISK)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> ([bool; 2], Option<usize>) {
        let state = self.state();
        (state.installed, state.active)
    }

    pub fn request(self: &Arc<Self>, index: usize, action: Action) -> BoxFut<'static, Result<(), ErrorCode>> {
        let generation = {
            let mut state = self.state();
            state.generation += 1;
            self.cancel.send_replace(state.generation);
            state.generation
        };
        let manager = self.clone();
        let (tx, rx) = oneshot::channel();
        self.rt
            .spawn(
                "Japanese dictionary",
                Box::pin(async move {
                    let _guard = manager.serial.lock().await;
                    let result = manager.run(index, action, generation).await;
                    let _ = tx.send(result);
                }),
            )
            .detach();
        Box::pin(async move { rx.await.unwrap_or(Err(ErrorCode::Internal)) })
    }

    pub fn local_ipadic(&self) -> bool {
        self.local_ipadic
    }

    async fn stage(
        &self,
        index: usize,
        pin: &Pin,
        generation: u64,
        mut cancel: watch::Receiver<u64>,
    ) -> Result<tempfile::TempDir, ErrorCode> {
        let pack = self.ipadic.as_ref().filter(|_| index == 0);
        let (limit, hash) = pack.map_or_else(|| (pin.bytes, pin.hash.to_owned()), |p| (p.bytes, p.hash.clone()));
        let root = self.root.clone();
        let bytes = if let Some(local) = pack.filter(|p| self.local_ipadic || p.local.is_file()) {
            let path = local.local.clone();
            tokio::task::spawn_blocking(move || super::packs::read_limited(&path, limit))
                .await
                .map_err(|_| BAD)?
                .map_err(|_| BAD)?
        } else {
            let url = match pack.and_then(|p| p.remote.clone()) {
                Some(url) => url,
                None => pin.url.parse().map_err(|_| BAD)?,
            };
            let mut request = Request::get(url, Service::Assets);
            request.max_bytes = Some(limit);
            request.timeout_ms = 300_000;
            request.public_only = true;
            tokio::select! {
                _ = cancel.changed() => return Err(CANCELLED),
                result = self.net.send(request) => result.map_err(|e| match e.code {
                    ErrorCode::PermissionDenied => ErrorCode::Offline,
                    code => code,
                })?.body,
            }
        };
        tokio::task::spawn_blocking(move || unpack(&root, limit, &hash, bytes, || *cancel.borrow() != generation))
            .await
            .map_err(|_| BAD)?
    }

    async fn run(self: &Arc<Self>, index: usize, action: Action, generation: u64) -> Result<(), ErrorCode> {
        let cancel = self.cancel.subscribe();
        if *cancel.borrow() != generation || action == Action::Cancel {
            return Ok(());
        }
        let pin = PINS.get(index).ok_or(BAD)?;
        let path = self.root.join(pin.hash);
        if action == Action::Install {
            if self.state().installed[index] {
                return Ok(());
            }
            let stage = self.stage(index, pin, generation, cancel).await?;
            let mut state = self.state();
            if generation != state.generation {
                return Err(CANCELLED);
            }
            // Only replace a previously interrupted installation. The stage
            // and final path are on the same volume.
            if path.exists() && !path.join(".complete").is_file() {
                fs::remove_dir_all(&path).map_err(|_| DISK)?;
            }
            fs::rename(stage.path(), path).map_err(|_| DISK)?;
            state.installed[index] = true;
            return Ok(());
        }
        let select = action == Action::Use;
        let remove = action == Action::Remove;
        let next = if select {
            let dir = path.clone();
            Some(Arc::new(
                tokio::task::spawn_blocking(move || Japanese::load(DictSource::Directory(dir)))
                    .await
                    .map_err(|_| BAD)?
                    .map_err(|_| BAD)?,
            ))
        } else {
            None
        };
        let changed = {
            let mut state = self.state();
            if generation != state.generation {
                return Err(CANCELLED);
            }
            let changed = !remove || state.active == Some(index);
            if changed {
                fs::create_dir_all(&self.root).map_err(|_| DISK)?;
                let mut tmp = tempfile::NamedTempFile::new_in(&self.root).map_err(|_| DISK)?;
                if select {
                    tmp.write_all(pin.name.as_bytes()).map_err(|_| DISK)?;
                }
                tmp.as_file().sync_all().map_err(|_| DISK)?;
                tmp.persist(self.root.join("selected")).map_err(|_| DISK)?;
                self.reader.select(next);
                state.active = select.then_some(index);
            }
            changed
        };
        if changed && let Some(cx) = self.engine.get() {
            if select {
                first_layers(cx).await;
            }
            crate::handlers::lyrics::readings_changed(cx);
        }
        // Release the reader first, then retire the directory atomically. A
        // failed cleanup must not keep the old dictionary in search.
        let removed = if remove {
            let target = self.root.clone();
            let retired = tokio::task::spawn_blocking(move || {
                let trash = tempfile::tempdir_in(target).map_err(|_| DISK)?;
                fs::rename(path, trash.path().join("dictionary")).map_err(|_| DISK)?;
                Ok::<_, ErrorCode>(trash)
            })
            .await
            .map_err(|_| DISK)?;
            match retired {
                Ok(trash) => {
                    self.state().installed[index] = false;
                    tokio::task::spawn_blocking(move || trash.close())
                        .await
                        .map_err(|_| DISK)?
                        .map_err(|_| DISK)
                }
                Err(error) => Err(error),
            }
        } else {
            Ok(())
        };
        if changed {
            self.reindex(select.then_some(index)).await?;
        }
        removed
    }
}

/// The saved layers are also the first-use marker. Even an explicit choice
/// matching the old defaults must survive a dictionary switch or reinstall.
async fn first_layers(cx: &EngineCx) {
    let key = SettingKey::LyricsLayers;
    if cx.slices.settings.get().values.contains_key(&key) {
        return;
    }
    let layers = LyricLayers {
        reading: false,
        romanized: true,
        ..LyricLayers::default()
    };
    let intent = SettingsIntent::Set {
        key,
        value: serde_json::json!(layers),
    };
    if let Err(error) = crate::handlers::settings::handle(cx, intent).await {
        tracing::warn!(code = ?error.code, "could not save first dictionary layer preferences");
    }
}

fn index_key(active: Option<usize>) -> &'static str {
    active.map_or("none", |i| PINS[i].hash)
}

#[cfg(test)]
mod tests;

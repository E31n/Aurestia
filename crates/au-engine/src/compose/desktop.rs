//! Desktop composition. APP-03 moves the temporary local source management to source intents.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use au_audio::backend::RustAudio;
use au_audio::bytes::Files;
use au_audio::output::{CpalSink, Sink};
use au_contracts::engine::{
    CoverData, EngineApi, Intent, PlayTarget, Query, QueryResult, QueueIntent, SourceState, SourceStatus, Start,
    SystemWarning,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{CoverId, SourceId, TrackId};
use au_contracts::provider::{MediaProvider, Providers, SourceConfig, SourceKind};
use au_contracts::rt::{BoxFut, Runtime};
use au_library::ingest::{CancelToken, Ingest, ScanProgress};
use au_net::http::{Net, NetConfig};
use au_platform::media_controls::{CoverPath, MediaControls, RawHandle};
use au_platform::paths::{DesktopPlatform, DiskFiles, Paths};
use au_provider_local::{LocalProvider, Root};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::sources::{SourceRepo, StoredSource};
use serde::Deserialize;
use tokio::sync::{Mutex, watch};

use crate::spine::{EngineCx, Event, Part};
use crate::{Engine, EngineBuilder};

pub use au_net::http::install_crypto_provider;

pub struct Desktop {
    pub engine: Arc<dyn EngineApi>,
    core: Arc<Engine>,
    sources: EngineCx,
    imports: Arc<Mutex<()>>,
    cancel: CancelToken,
}

/// Call on the runtime, before opening the first window.
pub async fn desktop(paths: Paths, rt: Arc<dyn Runtime>) -> Result<Desktop, CoreError> {
    let sink = CpalSink::new(rt.clone());
    with_sink(paths, rt, Box::new(sink)).await
}

/// Same startup and restoration with a caller-supplied sound device.
pub async fn with_sink(paths: Paths, rt: Arc<dyn Runtime>, sink: Box<dyn Sink>) -> Result<Desktop, CoreError> {
    let cfg = DbConfig {
        location: DbLocation::File(paths.data.join("aurestia.db")),
        readers: 4,
    };
    let files = Arc::new(DiskFiles::from_paths(&paths));
    let platform = DesktopPlatform::new(paths, rt.clone())?;
    let db = Db::open(cfg, rt.clone())
        .await
        .inspect_err(|error| {
            tracing::warn!(code = ?error.code, "cannot open the library");
        })
        .ok();
    let core = Arc::new(
        EngineBuilder {
            platform,
            files,
            db,
            net: Some(Net::new(NetConfig::new(), rt.clone())),
            audio: RustAudio::new(rt.clone(), sink, Arc::new(Files)),
            rt,
            factories: Default::default(),
            hooks: Default::default(),
        }
        .build(),
    );
    let sources = core.cx(Part::Sources);
    let imports = Arc::new(Mutex::new(()));
    // Reading the source records overlaps session restoration. Never walk a music folder at startup.
    if let Ok(db) = sources.db() {
        let hold = sources.hold();
        // If ready times out, a new import still must not race the old source list.
        let restoring = imports.clone().lock_owned().await;
        let list = SourceRepo::new(db.clone()).list();
        let cx = sources.clone();
        sources
            .spawn(async move {
                let _hold = hold;
                let _restoring = restoring;
                match list.await {
                    Ok(stored) => {
                        for entry in stored {
                            if entry.config.enabled
                                && entry.config.kind == SourceKind::Local
                                && let Err(error) = mount(&cx, entry)
                            {
                                cx.report(&error);
                            }
                        }
                    }
                    Err(error) => cx.report(&error),
                }
            })
            .detach();
    } else {
        sources.warn(SystemWarning::PartFailed {
            name: "database".into(),
        });
    }
    core.ready().await;
    Ok(Desktop {
        engine: core.clone(),
        core,
        sources,
        imports,
        cancel: CancelToken::new(),
    })
}

impl Desktop {
    pub fn runtime(&self) -> &Arc<dyn Runtime> {
        &self.sources.rt
    }

    pub fn media_controls(&self, handle: Option<RawHandle>) -> Result<MediaControls, CoreError> {
        MediaControls::start(
            self.engine.clone(),
            self.runtime().clone(),
            handle,
            Covers(self.engine.clone()),
        )
    }

    pub async fn shutdown(&self) {
        self.cancel.cancel();
        self.core.shutdown().await;
    }

    /// Both a first import and a rescan. The provider is usable as soon as the first batch commits.
    pub async fn add_folder(&self, path: PathBuf) -> Result<(), CoreError> {
        let _import = self.imports.lock().await;
        let path = absolute(&path)?;
        if !path.is_dir() {
            return Err(CoreError::new(ErrorCode::NotFound, "cannot open the music folder"));
        }
        let source = self.folder(&path).await?;
        let cx = &self.sources;
        let provider = cx
            .providers
            .get(source)
            .ok_or_else(|| CoreError::new(ErrorCode::Offline, "no local source"))?;
        let db = cx.db()?.clone();
        let ingest = Ingest::new(
            db.clone(),
            cx.rt.clone(),
            cx.hooks.reading.clone(),
            cx.hooks.likes.clone(),
        );
        let (send, mut progress) = watch::channel(ScanProgress::default());
        self.progress(source, ScanProgress::default());
        let scan = ingest.run(provider.as_ref(), true, send, self.cancel.clone());
        tokio::pin!(scan);
        let mut next_refresh = 0;
        let result = loop {
            tokio::select! {
                result = &mut scan => break result,
                Ok(()) = progress.changed() => {
                    let batch = *progress.borrow_and_update();
                    self.progress(source, batch);
                    // Keep browsing responsive without rebuilding the entire search index for every batch.
                    if batch.done > 0 && cx.rt.mono_ms() >= next_refresh {
                        next_refresh = cx.rt.mono_ms() + 750;
                        if let Ok(counts) = LibraryRepo::new(db.clone()).counts().await {
                            cx.slices.library.update(|library| {
                                library.tracks = counts.tracks;
                                library.revision += 1;
                            });
                        }
                    }
                }
            }
        };
        // Even a failed walk may have committed whole batches.
        cx.emit(Event::ScanFinished { source });
        let stored = SourceRepo::new(db).get(source).await;
        cx.slices.sources.update(|slice| {
            if let Some(status) = slice.sources.iter_mut().find(|s| s.config.id == source) {
                if let Ok(entry) = stored {
                    status.tracks = entry.tracks;
                    status.last_sync_at = entry.last_sync_at;
                }
                status.state = match &result {
                    Ok(_) => SourceState::Idle,
                    Err(error) => SourceState::Failed { error: error.clone() },
                };
            }
        });
        if let Err(error) = &result {
            cx.report(error);
        }
        result.map(|_| ())
    }

    fn progress(&self, source: SourceId, ScanProgress { done, total }: ScanProgress) {
        self.sources.slices.sources.update(|slice| {
            if let Some(status) = slice.sources.iter_mut().find(|s| s.config.id == source) {
                status.state = SourceState::Syncing { done, total };
            }
        });
    }

    /// A file association must not silently import the rest of the directory. Store just the requested
    /// items through the library's live-result path, in command-line order.
    pub async fn open_files(&self, paths: Vec<PathBuf>) {
        let _import = self.imports.lock().await;
        let mut ids = Vec::new();
        for path in paths {
            match self.file(&path).await {
                Ok(id) => ids.push(id),
                Err(error) => self.sources.report(&error),
            }
        }
        if !ids.is_empty() {
            self.engine.dispatch(Intent::Queue(QueueIntent::Play {
                what: PlayTarget::Tracks(ids),
                start: Start::First,
                shuffle: None,
            }));
        }
    }

    async fn file(&self, path: &Path) -> Result<TrackId, CoreError> {
        let path = absolute(path)?;
        let mut meta = au_meta::read::read_file(&path)?;
        let parent = path.parent().ok_or_else(invalid_path)?;
        if self.root_for(&path).is_none() {
            self.folder(parent).await?;
        }
        let (source, root) = self.root_for(&path).ok_or_else(invalid_path)?;
        let relative = path.strip_prefix(&root.path).map_err(|_| invalid_path())?;
        let name = relative
            .iter()
            .map(|part| part.to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        meta.track.item = format!("{}/{name}", root.id);
        if meta.embedded_cover {
            meta.track.cover_key = Some(meta.track.item.clone());
        }
        let target = PlayTarget::Remote {
            source,
            items: vec![meta.track],
        };
        let songs = self.sources.library().expand(&target).await?;
        songs
            .first()
            .map(|song| song.track)
            .ok_or_else(|| CoreError::new(ErrorCode::MediaUnplayable, "the file could not be added to the queue"))
    }

    fn root_for(&self, file: &Path) -> Option<(SourceId, Root)> {
        self.sources.slices.sources.get().sources.iter().find_map(|source| {
            let root = roots(&source.config)
                .ok()?
                .into_iter()
                .find(|r| file.starts_with(&r.path))?;
            Some((source.config.id, root))
        })
    }

    async fn folder(&self, path: &Path) -> Result<SourceId, CoreError> {
        let cx = &self.sources;
        for status in &cx.slices.sources.get().sources {
            if roots(&status.config)?.iter().any(|root| root.path == path) {
                return Ok(status.config.id);
            }
        }
        let repo = SourceRepo::new(cx.db()?.clone());
        let path_text = path.to_str().ok_or_else(invalid_path)?;
        let mut config = SourceConfig {
            id: SourceId(0),
            kind: SourceKind::Local,
            name: path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: serde_json::json!({ "roots": [{ "id": "root", "path": path_text }] }),
        };
        config.id = repo.add(config.clone(), cx.rt.unix_ms()).await?;
        let id = config.id;
        mount(
            cx,
            StoredSource {
                config,
                last_sync_at: None,
                tracks: 0,
            },
        )?;
        Ok(id)
    }
}

fn absolute(path: &Path) -> Result<PathBuf, CoreError> {
    std::path::absolute(path).map_err(|_| invalid_path())
}

fn invalid_path() -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, "invalid local path")
}

fn roots(config: &SourceConfig) -> Result<Vec<Root>, CoreError> {
    #[derive(Deserialize)]
    struct Folder {
        id: String,
        path: PathBuf,
    }
    let folders: Vec<Folder> = serde_json::from_value(config.options["roots"].clone()).map_err(|_| invalid_path())?;
    if folders.is_empty() || folders.iter().any(|r| r.id.is_empty() || !r.path.is_absolute()) {
        return Err(invalid_path());
    }
    Ok(folders
        .into_iter()
        .map(|Folder { id, path }| Root { id, path })
        .collect())
}

fn mount(cx: &EngineCx, entry: StoredSource) -> Result<(), CoreError> {
    let config = entry.config;
    let provider = Arc::new(LocalProvider::new(config.id, roots(&config)?, cx.rt.clone()));
    let capabilities = provider.capabilities();
    cx.providers.put(provider);
    cx.slices.sources.update(|slice| {
        slice.sources.push(SourceStatus {
            config,
            state: SourceState::Idle,
            tracks: entry.tracks,
            last_sync_at: entry.last_sync_at,
            capabilities,
        });
    });
    Ok(())
}

struct Covers(Arc<dyn EngineApi>);

impl CoverPath for Covers {
    fn cover_path(&self, id: CoverId) -> BoxFut<'_, Option<String>> {
        Box::pin(async move {
            match self.0.query(Query::Cover { id, px: 512 }).await {
                Ok(QueryResult::Cover(CoverData::Path(path))) => Some(path),
                _ => None,
            }
        })
    }
}

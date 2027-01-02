//! The engine for computers: folders of this computer, all kinds of servers, and its own files.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use au_audio::backend::RustAudio;
use au_audio::output::{CpalSink, Sink};
use au_contracts::engine::{
    CoverData, EngineApi, Intent, PlayTarget, Query, QueryResult, QueueIntent, SourceIntent, Start, SystemWarning,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{CoverId, SourceId, TrackId};
use au_contracts::platform::{Platform as _, Secret};
use au_contracts::provider::{MediaProvider, SourceConfig, SourceKind};
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_library::likes::LikeSync;
use au_net::http::{Net, NetConfig};
use au_platform::media_controls::{CoverPath, MediaControls, RawHandle};
use au_platform::paths::{DesktopPlatform, DiskFiles, Paths};
use au_platform::secrets::Keychain;
use au_provider_local::{LocalProvider, Root};
use au_store::db::{Db, DbConfig, DbLocation};
use serde::Deserialize;
use tokio::sync::{Mutex, mpsc};

use super::plugins::Plugins;
use super::providers::{self, Later, News, Sound};
use crate::handlers::sources;
use crate::spine::{EngineCx, Part};
use crate::{Engine, EngineBuilder, Hooks, ProviderFactory};

pub use au_net::http::install_crypto_provider;

#[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
mod dictionaries;
mod packs;

pub struct Desktop {
    pub packs: Arc<packs::Packs>,
    #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
    pub dictionaries: Arc<dictionaries::Dictionaries>,
    pub engine: Arc<dyn EngineApi>,
    core: Arc<Engine>,
    sources: EngineCx,
    /// Files that are opened together become one source, not one each.
    opening: Mutex<()>,
    /// Sends likes to the servers as long as the app runs.
    _likes: Option<TaskHandle>,
}

/// Call on the runtime, before opening the first window.
pub async fn desktop(paths: Paths, rt: Arc<dyn Runtime>) -> Result<Desktop, CoreError> {
    let sink = CpalSink::new(rt.clone());
    with_sink(paths, rt, Box::new(sink)).await
}

/// Same startup and restoration with a caller-supplied sound device.
pub async fn with_sink(paths: Paths, rt: Arc<dyn Runtime>, sink: Box<dyn Sink>) -> Result<Desktop, CoreError> {
    let platform = DesktopPlatform::new(paths.clone(), rt.clone())?;
    compose(paths, platform, rt, sink).await
}

/// For tests: without a sound device, and with passwords that stay out of the user's keychain.
pub async fn with_keychain(
    paths: Paths,
    rt: Arc<dyn Runtime>,
    sink: Box<dyn Sink>,
    keychain: Arc<dyn Keychain>,
) -> Result<Desktop, CoreError> {
    let platform = DesktopPlatform::with_keychain(paths.clone(), keychain, rt.clone())?;
    compose(paths, platform, rt, sink).await
}

async fn compose(
    paths: Paths,
    platform: Arc<DesktopPlatform>,
    rt: Arc<dyn Runtime>,
    sink: Box<dyn Sink>,
) -> Result<Desktop, CoreError> {
    au_theme::skin::load_theme_directory(&paths.data.join("themes"));
    let cfg = DbConfig {
        location: DbLocation::File(paths.data.join("aurestia.db")),
        readers: 4,
    };
    let files = Arc::new(DiskFiles::from_paths(&paths));
    let spill = paths.cache.join("streams");
    let plugins = Arc::new(Plugins::new(
        paths.config.join("plugins"),
        paths.data.join("plugins"),
        paths.logs.join("plugins"),
    ));
    // What a crash left behind. A stream belongs to one run only.
    let _ = std::fs::remove_dir_all(&spill);
    let db = Db::open(cfg, rt.clone())
        .await
        .inspect_err(|error| {
            tracing::warn!(code = ?error.code, "cannot open the library");
        })
        .ok();
    if let Some(db) = &db {
        let dirs = platform.dirs();
        if let Err(error) = db.follow_folders(vec![dirs.data, dirs.cache]).await {
            tracing::warn!(code = ?error.code, "the paths in the library do not follow its folder");
        }
    }
    let net = Net::new(NetConfig::new(), rt.clone());
    let packs = packs::Packs::open(paths.data.join("packs"), net.clone(), rt.clone());
    let readings = Arc::new(super::readings::Embedded::default());
    #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
    let dictionaries =
        dictionaries::Dictionaries::open(&paths, net.clone(), rt.clone(), readings.clone(), packs.clone()).await;
    let (news, heard) = mpsc::unbounded_channel();
    let mut factories = providers::servers(&net, &rt, &news);
    factories.insert(SourceKind::Local, Arc::new(Folders { rt: rt.clone(), news }));
    let open = Arc::new(Later::default());
    let likes = db.clone().map(|db| LikeSync::new(db, open.clone(), rt.clone()));
    let sound = Sound {
        net: net.clone(),
        rt: rt.clone(),
        spill,
        sources: open.clone(),
        network: platform.network(),
        hungry: Arc::default(),
    };
    let core = Arc::new(
        EngineBuilder {
            platform,
            files,
            db,
            net: Some(net),
            audio: RustAudio::new(rt.clone(), sink, Arc::new(sound)),
            rt,
            factories,
            hooks: Hooks {
                likes: likes.clone().map(|likes| Arc::new(likes) as _),
                reading: Some(readings),
                plugins: Some(plugins.clone()),
            },
        }
        .build(),
    );
    let sources = core.cx(Part::Sources);
    open.fill(&sources);
    providers::follow(&sources, heard);
    if sources.db().is_err() {
        sources.warn(SystemWarning::PartFailed {
            name: "database".into(),
        });
    }
    core.ready().await;
    #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
    dictionaries.connect(sources.clone());
    plugins.reload(&sources).await;
    Ok(Desktop {
        #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
        dictionaries,
        packs,
        engine: core.clone(),
        core,
        sources,
        opening: Mutex::default(),
        _likes: likes.map(|likes| likes.start()),
    })
}

impl Desktop {
    /// A manual SQLite snapshot, independent of portable settings and rolling recovery files.
    /// The path comes only from a native save dialog. Never replace an existing file.
    pub async fn backup_database(&self, path: PathBuf) -> Result<(), CoreError> {
        let parent = path
            .parent()
            .filter(|_| path.is_absolute())
            .ok_or_else(|| CoreError::new(ErrorCode::InvalidInput, "choose an absolute backup path"))?;
        let io = |error: std::io::Error| {
            let code = match error.kind() {
                std::io::ErrorKind::AlreadyExists => ErrorCode::Conflict,
                std::io::ErrorKind::StorageFull => ErrorCode::StorageFull,
                _ => ErrorCode::PermissionDenied,
            };
            CoreError::new(code, "could not save database copy")
        };
        let file = tempfile::NamedTempFile::new_in(parent).map_err(io)?;
        self.sources.db()?.backup_to(file.path()).await?;
        file.as_file().sync_all().map_err(io)?;
        file.persist_noclobber(path).map_err(|e| io(e.error))?;
        Ok(())
    }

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

    /// Resolves verified public HTTPS cover URLs for Discord presence without exposing private URLs.
    pub fn discord_covers(&self) -> impl au_platform::discord::CoverUrl {
        DiscordCovers(self.core.cx(Part::Covers))
    }

    pub async fn shutdown(&self) {
        self.core.shutdown().await;
    }

    /// The window has the focus again: servers that were not asked for a while are asked now.
    pub fn focused(&self) {
        self.sources.focused();
    }

    /// A file association must not silently import the rest of the directory. Store just the requested
    /// items through the library's live-result path, in command-line order.
    pub async fn open_files(&self, paths: Vec<PathBuf>) {
        let _opening = self.opening.lock().await;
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
            self.opened_folder(parent).await?;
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

    /// Makes the files of this folder playable without reading the folder.
    async fn opened_folder(&self, path: &Path) -> Result<(), CoreError> {
        let path = path.to_str().ok_or_else(invalid_path)?;
        let list = self.sources.slices.sources.get();
        let intent = match list.sources.iter().find(|source| is_opened(&source.config)) {
            Some(source) => {
                let mut config = source.config.clone();
                let folders = config.options["roots"].as_array_mut().ok_or_else(invalid_path)?;
                let id = format!("opened-{}", folders.len() + 1);
                folders.push(serde_json::json!({ "id": id, "path": path }));
                SourceIntent::Update { config, secret: None }
            }
            None => SourceIntent::Add {
                config: SourceConfig {
                    id: SourceId(0),
                    kind: SourceKind::Local,
                    name: "Opened files".into(),
                    enabled: true,
                    priority: 0,
                    base_url: None,
                    username: None,
                    options: serde_json::json!({ "roots": [{ "id": "opened-1", "path": path }], "opened": true }),
                },
                secret: None,
            },
        };
        sources::handle(&self.sources, intent).await
    }
}

/// Folders of this computer. The provider tells when something in them changes.
struct Folders {
    rt: Arc<dyn Runtime>,
    news: mpsc::UnboundedSender<News>,
}

impl ProviderFactory for Folders {
    fn build(&self, config: SourceConfig, _: Option<Secret>) -> Result<Arc<dyn MediaProvider>, CoreError> {
        let roots = roots(&config)?;
        if is_opened(&config) {
            return Ok(Arc::new(LocalProvider::opened(config.id, roots, self.rt.clone())));
        }
        let provider = LocalProvider::new(config.id, roots, self.rt.clone());
        // A test of the settings has no id yet and watches nothing.
        if config.id.0 > 0 {
            let mut changes = provider.watch();
            let news = self.news.clone();
            let watching = async move {
                while changes.recv().await.is_some() {
                    if news.send(News::Changed(config.id)).is_err() {
                        return;
                    }
                }
            };
            self.rt.spawn("folder changes", Box::pin(watching)).detach();
        }
        Ok(Arc::new(provider))
    }
}

fn is_opened(config: &SourceConfig) -> bool {
    config.kind == SourceKind::Local && config.options["opened"] == true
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

struct DiscordCovers(EngineCx);

impl au_platform::discord::CoverUrl for DiscordCovers {
    fn cover_url(&self, track: TrackId) -> BoxFut<'_, Option<String>> {
        let cx = self.0.clone();
        Box::pin(async move { crate::handlers::covers::playing_cover_url(&cx, track).await })
    }
}

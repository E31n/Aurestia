//! Composition for the two browser workers. The backend sends resolved streams
//! directly to the audio worker, away from the screen and its history.

// These modules are private to desktop in compose/mod.rs. Compile the very same factories
// here until the parent module exposes them on both targets.
#[path = "providers.rs"]
mod providers;
#[path = "readings.rs"]
mod readings;

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

use au_audio::bytes::{ByteOpener, Opened};
use au_audio::decode::ByteSource;
use au_audio::output_web::WebBackend;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::library::Readings;
use au_contracts::platform::{Network, Secret};
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, ScanBatch, ScanSink, SourceConfig, SourceKind, StreamRequest, StreamSource,
    SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_library::likes::LikeSync;
use au_net::http::{Net, NetConfig};
use au_platform::web::{WebFiles, WebFolder, WebPlatform, WebRuntime, WorkerFile};
use au_store::db::{Db, DbConfig, DbLocation};
use tokio::sync::{mpsc, watch};

use crate::spine::Part;
use crate::{Engine, EngineBuilder, Hooks, ProviderFactory};

pub struct Web {
    pub engine: Arc<Engine>,
    news: mpsc::UnboundedSender<providers::News>,
    _likes: TaskHandle,
}

impl Web {
    pub fn focused(&self) {
        self.engine.cx(Part::Sources).focused();
    }

    pub fn reconnected(&self, source: SourceId) {
        let _ = self.news.send(providers::News::Changed(source));
    }
}

/// Open the library only after the page has acquired its exclusive lock. An inaccessible
/// library is an actionable startup failure. Never replace it with an empty volatile one.
pub async fn web(
    platform: WebPlatform,
    audio: WebBackend,
    local_files: bool,
    reading: Option<Arc<dyn Readings>>,
) -> Result<Web, CoreError> {
    let rt: Arc<dyn Runtime> = Arc::new(WebRuntime);
    let config = DbConfig {
        location: DbLocation::Opfs("aurestia.db".into()),
        readers: 0,
    };
    let db = Db::open(config, rt.clone()).await?;
    let net = Net::new(NetConfig::new(), rt.clone());
    let (news, heard) = mpsc::unbounded_channel();
    let mut factories = providers::servers(&net, &rt, &news);
    if local_files {
        factories.insert(SourceKind::Local, Arc::new(Folders));
    }
    let open = Arc::new(providers::Later::default());
    let likes = Arc::new(LikeSync::new(db.clone(), open.clone(), rt.clone()));
    let engine = Arc::new(
        EngineBuilder {
            platform: Arc::new(platform),
            files: Arc::new(WebFiles),
            rt,
            db: Some(db),
            net: Some(net),
            audio: Arc::new(audio),
            factories,
            hooks: Hooks {
                likes: Some(likes.clone()),
                reading: Some(reading.unwrap_or_else(|| Arc::new(readings::Embedded::default()))),
                plugins: None,
            },
        }
        .build(),
    );
    let sources = engine.cx(Part::Sources);
    open.fill(&sources);
    providers::follow(&sources, heard);
    engine.ready().await;
    Ok(Web {
        engine,
        news,
        _likes: likes.start(),
    })
}

/// The browser enforces certificates and keeps a bounded stream in memory. The decoder
/// cannot borrow the engine's provider registry, platform observers or network client.
pub fn audio_sources(local_files: bool) -> Arc<dyn ByteOpener> {
    let rt = Arc::new(WebRuntime);
    Arc::new(Songs {
        local_files,
        http: providers::Sound {
            net: Net::new(NetConfig::new(), rt.clone()),
            rt,
            spill: Default::default(),
            sources: Arc::default(),
            network: watch::channel(Network::Metered).1,
            hungry: Arc::default(),
        },
    })
}

struct Songs {
    local_files: bool,
    http: providers::Sound,
}

impl ByteOpener for Songs {
    fn open(&self, source: StreamSource) -> BoxFut<'static, Result<Opened, CoreError>> {
        if matches!(source, StreamSource::Http { .. }) {
            return self.http.open(source);
        }
        let allowed = self.local_files;
        Box::pin(async move {
            let file = match source {
                // Downloads live inside the app. They are independent of folder access.
                StreamSource::File { path } => WebFiles::open(&path).await?,
                StreamSource::Blob { key } if allowed => {
                    let (root, path) = key.split_once('/').ok_or_else(invalid)?;
                    let folder = WebFolder::restore(root).await?;
                    WorkerFile::new(&folder.file(path).await?)?
                }
                _ => return Err(CoreError::new(ErrorCode::Unsupported, "no such browser source")),
            };
            Ok(Opened {
                bytes: Box::new(Song(file)),
                arrived: None,
            })
        })
    }
}

struct Song(WorkerFile);

impl Read for Song {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.0.read(out)
    }
}

impl Seek for Song {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.0.seek(to)
    }
}

impl ByteSource for Song {
    fn len(&self) -> Option<u64> {
        Some(self.0.size())
    }

    fn is_live(&self) -> bool {
        false
    }
}

// au-provider-local's web module is still empty. One picked directory or group of
// copied files is one source. Only its opaque IndexedDB key goes into the database.
struct Folders;

fn invalid() -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, "invalid browser folder")
}

impl ProviderFactory for Folders {
    fn build(&self, config: SourceConfig, _: Option<Secret>) -> Result<Arc<dyn MediaProvider>, CoreError> {
        let roots = config.options["roots"].as_array().ok_or_else(invalid)?;
        let [root] = roots.as_slice() else {
            return Err(invalid());
        };
        let key = root["id"]
            .as_str()
            .filter(|key| !key.is_empty() && !key.contains('/'))
            .ok_or_else(invalid)?;
        Ok(Arc::new(Folder {
            id: config.id,
            key: key.to_owned(),
            name: config.name,
        }))
    }
}

struct Folder {
    id: SourceId,
    key: String,
    name: String,
}

impl MediaProvider for Folder {
    fn source(&self) -> SourceId {
        self.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::INDEXABLE
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(async move {
            WebFolder::restore(&self.key).await?.ensure_access().await?;
            Ok(Health {
                latency_ms: 0,
                server_name: self.name.clone(),
                server_version: None,
                capabilities: self.capabilities(),
                warning: None,
            })
        })
    }

    fn scan<'a>(
        &'a self,
        _: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async move {
            let folder = WebFolder::restore(&self.key).await?;
            folder.ensure_access().await?;
            let mut dirs = vec![String::new()];
            let mut batch = ScanBatch::default();
            while let Some(dir) = dirs.pop() {
                for entry in folder.list(&dir).await? {
                    if sink.cancelled() {
                        return Err(CoreError::new(ErrorCode::Cancelled, "folder scan stopped"));
                    }
                    let path = if dir.is_empty() {
                        entry.name.clone()
                    } else {
                        format!("{dir}/{}", entry.name)
                    };
                    if entry.folder {
                        dirs.push(path);
                        continue;
                    }
                    let mut file = WorkerFile::new(&folder.file(&path).await?)?;
                    let Ok(meta) = au_meta::read::read(&mut file, &entry.name) else {
                        continue;
                    };
                    let mut track = meta.track;
                    track.item = format!("{}/{}", self.key, path);
                    track.path = Some(path);
                    track.modified_at = Some(entry.modified_at);
                    batch.upserts.push(track);
                    batch.done += 1;
                    if batch.upserts.len() == 100 {
                        let done = batch.done;
                        sink.batch(batch).await?;
                        batch = ScanBatch {
                            done,
                            ..Default::default()
                        };
                    }
                }
            }
            if !batch.upserts.is_empty() {
                sink.batch(batch).await?;
            }
            Ok(SyncCursor(String::new()))
        })
    }

    fn resolve<'a>(&'a self, item: &'a str, _: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(async move {
            if item.split_once('/').is_none_or(|(root, _)| root != self.key) {
                return Err(invalid());
            }
            Ok(StreamSource::Blob { key: item.to_owned() })
        })
    }
}

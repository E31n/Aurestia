//! Android supplies the application directories and Media3 player.

mod music;

pub use music::{AndroidMedia, MusicRows};
use std::path::PathBuf;
use std::sync::Arc;

use au_contracts::audio::AudioBackend;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Secret;
use au_contracts::provider::{MediaProvider, SourceConfig, SourceKind};
use au_contracts::rt::Runtime;
use au_net::http::{Net, NetConfig, install_crypto_provider};
use au_platform::paths::DiskFiles;
use au_provider_local::{LocalProvider, Root};
use au_store::db::{Db, DbConfig, DbLocation};
use serde::Deserialize;

use super::{plugins::Plugins, providers};
use crate::spine::Part;
use crate::{Engine, EngineBuilder, Hooks, ProviderFactory};

/// Run after setting up the platform verifier, on the engine runtime.
pub async fn android(
    platform: Arc<dyn AndroidMedia>,
    audio: Arc<dyn AudioBackend>,
    rt: Arc<dyn Runtime>,
) -> Result<Engine, CoreError> {
    install_crypto_provider();
    let dirs = platform.dirs();
    let data = PathBuf::from(&dirs.data);
    let db = Db::open(
        DbConfig {
            location: DbLocation::File(data.join("aurestia.db")),
            readers: 2,
        },
        rt.clone(),
    )
    .await?;
    let net = Net::new(NetConfig::new(), rt.clone());
    let (news, heard) = tokio::sync::mpsc::unbounded_channel();
    let mut factories = providers::servers(&net, &rt, &news);
    factories.insert(
        SourceKind::Local,
        Arc::new(Folders {
            device: platform.clone(),
            rt: rt.clone(),
            music: data.join("music"),
        }),
    );
    let plugins = Arc::new(Plugins::new(
        data.join("plugins"),
        data.join("plugin-data"),
        #[cfg(not(target_os = "android"))]
        PathBuf::from(&dirs.logs).join("plugins"),
    ));
    let engine = EngineBuilder {
        platform,
        audio,
        files: Arc::new(DiskFiles::new(dirs)),
        db: Some(db),
        net: Some(net),
        rt,
        factories,
        hooks: Hooks {
            plugins: Some(plugins.clone()),
            ..Hooks::default()
        },
    }
    .build();
    let sources = engine.cx(Part::Sources);
    providers::follow(&sources, heard);
    engine.ready().await;
    plugins.reload(&sources).await;
    Ok(engine)
}

struct Folders {
    device: Arc<dyn AndroidMedia>,
    rt: Arc<dyn Runtime>,
    music: PathBuf,
}

impl ProviderFactory for Folders {
    fn build(&self, config: SourceConfig, _: Option<Secret>) -> Result<Arc<dyn MediaProvider>, CoreError> {
        #[derive(Deserialize)]
        struct Folder {
            id: String,
            path: String,
        }

        let invalid = || CoreError::new(ErrorCode::InvalidInput, "choose a music folder");
        let folders: Vec<Folder> = serde_json::from_value(config.options["roots"].clone()).map_err(|_| invalid())?;
        if folders.is_empty() {
            return Err(invalid());
        }
        if folders.iter().all(|folder| folder.id == "android-audio") {
            let paths = folders.into_iter().map(|folder| folder.path).collect();
            return music::provider(config.id, config.name, paths, self.device.clone());
        }
        let base = self.music.canonicalize().map_err(|_| invalid())?;
        let mut roots = Vec::new();
        for folder in folders {
            let path = PathBuf::from(folder.path).canonicalize().map_err(|_| invalid())?;
            if folder.id.is_empty() || !path.starts_with(&base) || !path.is_dir() {
                return Err(invalid());
            }
            roots.push(Root { id: folder.id, path });
        }
        Ok(Arc::new(LocalProvider::new(config.id, roots, self.rt.clone())))
    }
}

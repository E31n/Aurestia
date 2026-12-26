//! Android supplies the application directories and Media3 player.
use std::path::PathBuf;
use std::sync::Arc;

use au_contracts::audio::AudioBackend;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::{Platform, Secret};
use au_contracts::provider::{MediaProvider, SourceConfig, SourceKind};
use au_contracts::rt::Runtime;
use au_net::http::{Net, NetConfig, install_crypto_provider};
use au_platform::paths::DiskFiles;
use au_provider_local::{LocalProvider, Root};
use au_store::db::{Db, DbConfig, DbLocation};
use serde::Deserialize;

use crate::{Engine, EngineBuilder, Hooks, ProviderFactories, ProviderFactory};

/// Run after setting up the platform verifier, on the engine runtime.
pub async fn android(
    platform: Arc<dyn Platform>,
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
    let mut factories = ProviderFactories::new();
    factories.insert(
        SourceKind::Local,
        Arc::new(Folders {
            rt: rt.clone(),
            music: data.join("music"),
        }),
    );
    let engine = EngineBuilder {
        platform,
        audio,
        files: Arc::new(DiskFiles::new(dirs)),
        db: Some(db),
        net: Some(Net::new(NetConfig::new(), rt.clone())),
        rt,
        factories,
        hooks: Hooks::default(),
    }
    .build();
    engine.ready().await;
    Ok(engine)
}

struct Folders {
    rt: Arc<dyn Runtime>,
    music: PathBuf,
}

impl ProviderFactory for Folders {
    fn build(&self, config: SourceConfig, _: Option<Secret>) -> Result<Arc<dyn MediaProvider>, CoreError> {
        #[derive(Deserialize)]
        struct Folder {
            id: String,
            path: PathBuf,
        }

        let invalid = || CoreError::new(ErrorCode::InvalidInput, "choose a music folder");
        let folders: Vec<Folder> = serde_json::from_value(config.options["roots"].clone()).map_err(|_| invalid())?;
        if folders.is_empty() {
            return Err(invalid());
        }
        let base = self.music.canonicalize().map_err(|_| invalid())?;
        let mut roots = Vec::new();
        for folder in folders {
            let path = folder.path.canonicalize().map_err(|_| invalid())?;
            if folder.id.is_empty() || !path.starts_with(&base) || !path.is_dir() {
                return Err(invalid());
            }
            roots.push(Root { id: folder.id, path });
        }
        Ok(Arc::new(LocalProvider::new(config.id, roots, self.rt.clone())))
    }
}

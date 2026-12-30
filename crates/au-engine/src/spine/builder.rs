//! Putting an engine together.

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::audio::AudioBackend;
use au_contracts::engine::{PluginCatalog, PluginChange};
use au_contracts::error::CoreError;
use au_contracts::library::{LikeHook, Readings};
use au_contracts::platform::{Files, Platform, Secret};
use au_contracts::provider::{MediaProvider, SourceConfig, SourceKind};
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync, Runtime};
use au_net::http::Net;
use au_store::db::Db;

use super::cx::{EngineCx, Shared};
use super::engine::Engine;
use super::part::{Domain, Part};
use super::table::{Filled, Modules};

/// Everything an engine needs from outside. `compose` fills it for each platform, a test with fakes.
pub struct EngineBuilder {
    pub rt: Arc<dyn Runtime>,
    pub platform: Arc<dyn Platform>,
    pub files: Arc<dyn Files>,
    pub db: Option<Db>,
    pub net: Option<Arc<Net>>,
    pub audio: Arc<dyn AudioBackend>,
    pub factories: ProviderFactories,
    pub hooks: Hooks,
}

/// Who can talk to which kind of source.
pub type ProviderFactories = BTreeMap<SourceKind, Arc<dyn ProviderFactory>>;

pub trait ProviderFactory: MaybeSend + MaybeSync {
    fn build(&self, config: SourceConfig, secret: Option<Secret>) -> Result<Arc<dyn MediaProvider>, CoreError>;
}

/// What other crates add to the library.
#[derive(Clone, Default)]
pub struct Hooks {
    pub likes: Option<Arc<dyn LikeHook>>,
    pub reading: Option<Arc<dyn Readings>>,
    /// Starts the programs in the plugin folder, where there can be any.
    pub plugins: Option<Arc<dyn PluginHost>>,
}

pub trait PluginHost: MaybeSend + MaybeSync {
    fn stop(&self);
    fn current_run(&self, id: &str) -> Option<u64>;
    fn catalog<'a>(&'a self, cx: &'a EngineCx, repository: &'a str) -> BoxFut<'a, Result<PluginCatalog, CoreError>>;
    fn change<'a>(&'a self, cx: &'a EngineCx, change: PluginChange) -> BoxFut<'a, Result<(), CoreError>>;
}

impl EngineBuilder {
    /// Starts every module. Wait for [`Engine::ready`] before the first screen is drawn.
    pub fn build(self) -> Engine {
        self.build_with(Filled)
    }

    /// For tests: with something else in the place of single modules.
    #[doc(hidden)]
    pub fn build_with(self, modules: impl Modules) -> Engine {
        let cx = EngineCx {
            rt: self.rt,
            platform: self.platform,
            files: self.files,
            audio: self.audio,
            factories: Arc::new(self.factories),
            hooks: self.hooks,
            slices: Arc::default(),
            frames: Arc::default(),
            providers: Arc::default(),
            db: self.db,
            net: self.net,
            part: Part::System,
            shared: Arc::new(Shared::new(modules)),
        };
        // Background modules start concurrently with the settings read.
        // Keep outside services blocked until that read succeeds.
        if cx.db.is_some()
            && let Some(net) = &cx.net
        {
            net.set_offline_only(true);
        }
        for domain in Domain::ALL {
            cx.serve(*domain);
        }
        for part in Part::ALL {
            cx.of(*part).start();
        }
        cx.shared.started.send_replace(true);
        Engine::new(cx)
    }
}

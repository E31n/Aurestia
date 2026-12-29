//! Every kind of source the app can talk to. One factory per kind goes into the engine, which opens, tests and
//! closes sources itself.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use au_audio::bytes::{ByteOpener, Hungry, Opened, Streams};
use au_contracts::engine::LiveHit;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::lyrics::RawLyrics;
use au_contracts::platform::{Network, Secret};
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, PlaybackReport, PlaylistWrite, Providers, RemotePlaylist, RemoteTrack,
    ScanSink, SimilarItem, SourceConfig, SourceKind, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};
use au_net::http::Net;
use au_provider_http::HttpPluginProvider;
use au_provider_jellyfin::JellyfinProvider;
use au_provider_subsonic::SubsonicProvider;
use tokio::sync::{OnceCell, mpsc, watch};
use url::Url;

use crate::spine::{EngineCx, ProviderSet, Publishers};
use crate::{ProviderFactories, ProviderFactory};

/// What a source noticed by itself.
pub(super) enum News {
    /// Files in one of its folders changed.
    Changed(SourceId),
    /// It has answered, and says now what it can do.
    Ready(SourceId),
}

/// The servers, for every platform. Folders are added by the platforms that have them.
pub(super) fn servers(net: &Arc<Net>, rt: &Arc<dyn Runtime>, news: &mpsc::UnboundedSender<News>) -> ProviderFactories {
    let mut kinds = ProviderFactories::new();
    let server = |kind| -> Arc<dyn ProviderFactory> {
        Arc::new(Server {
            kind,
            net: net.clone(),
            rt: rt.clone(),
            news: news.clone(),
        })
    };
    for kind in [SourceKind::Subsonic, SourceKind::Jellyfin, SourceKind::HttpPlugin] {
        kinds.insert(kind, server(kind));
    }
    kinds
}

/// Hands the news of the sources to the engine until it stops.
pub(super) fn follow(cx: &EngineCx, mut news: mpsc::UnboundedReceiver<News>) {
    let listener = cx.clone();
    cx.spawn_listener(async move {
        let cx = listener;
        loop {
            tokio::select! {
                () = cx.stopping() => return,
                heard = news.recv() => match heard {
                    Some(News::Changed(source)) => cx.folder_changed(source),
                    Some(News::Ready(source)) => cx.source_ready(source),
                    None => return,
                },
            }
        }
    })
    .detach();
}

struct Server {
    kind: SourceKind,
    net: Arc<Net>,
    rt: Arc<dyn Runtime>,
    news: mpsc::UnboundedSender<News>,
}

impl ProviderFactory for Server {
    fn build(&self, config: SourceConfig, secret: Option<Secret>) -> Result<Arc<dyn MediaProvider>, CoreError> {
        let (net, rt) = (self.net.clone(), self.rt.clone());
        Ok(match self.kind {
            SourceKind::Subsonic => Arc::new(SubsonicProvider::new(config, secret, net, rt)),
            SourceKind::Jellyfin => Arc::new(JellyfinProvider::new(config, secret, net, rt)?),
            SourceKind::HttpPlugin => Arc::new(Plugin {
                id: config.id,
                config,
                secret,
                net,
                rt,
                news: self.news.clone(),
                opened: OnceCell::new(),
            }),
            _ => return Err(CoreError::new(ErrorCode::Unsupported, "not a server")),
        })
    }
}

/// A plugin says only when asked what it can do. The first call asks, all later ones go straight through. Until then
/// it counts as one with a library, so that the engine reads it, which is that first call.
struct Plugin {
    id: SourceId,
    config: SourceConfig,
    secret: Option<Secret>,
    net: Arc<Net>,
    rt: Arc<dyn Runtime>,
    news: mpsc::UnboundedSender<News>,
    opened: OnceCell<HttpPluginProvider>,
}

impl Plugin {
    async fn open(&self) -> Result<&HttpPluginProvider, CoreError> {
        self.opened
            .get_or_try_init(|| async {
                let plugin = HttpPluginProvider::connect(
                    self.config.clone(),
                    self.secret.clone(),
                    self.net.clone(),
                    self.rt.clone(),
                )
                .await?;
                let _ = self.news.send(News::Ready(self.id));
                Ok(plugin)
            })
            .await
    }
}

impl MediaProvider for Plugin {
    fn source(&self) -> SourceId {
        self.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::HttpPlugin
    }

    fn capabilities(&self) -> Capabilities {
        self.opened
            .get()
            .map_or(Capabilities::INDEXABLE, MediaProvider::capabilities)
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(async move { self.open().await?.health().await })
    }

    fn scan<'a>(
        &'a self,
        since: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async move {
            let plugin = self.open().await?;
            if !plugin.capabilities().contains(Capabilities::INDEXABLE) {
                // Only searched, never read. An empty answer would hide the songs taken from it.
                return Err(CoreError::new(ErrorCode::Cancelled, "this plugin has no library").from_source(self.id));
            }
            plugin.scan(since, sink).await
        })
    }

    fn resolve<'a>(&'a self, item: &'a str, request: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(async move { self.open().await?.resolve(item, request).await })
    }

    fn search<'a>(&'a self, query: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<RemoteTrack>, CoreError>> {
        Box::pin(async move { self.open().await?.search(query, limit).await })
    }

    fn search_live<'a>(&'a self, query: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<LiveHit>, CoreError>> {
        Box::pin(async move { self.open().await?.search_live(query, limit).await })
    }

    fn cover<'a>(&'a self, key: &'a str, px: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        Box::pin(async move { self.open().await?.cover(key, px).await })
    }

    fn lyrics<'a>(&'a self, item: &'a str) -> BoxFut<'a, Result<Vec<RawLyrics>, CoreError>> {
        Box::pin(async move { self.open().await?.lyrics(item).await })
    }

    fn set_liked<'a>(&'a self, item: &'a str, liked: bool) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move { self.open().await?.set_liked(item, liked).await })
    }

    fn set_rating<'a>(&'a self, item: &'a str, rating: Option<u8>) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move { self.open().await?.set_rating(item, rating).await })
    }

    fn playlists(&self) -> BoxFut<'_, Result<Vec<RemotePlaylist>, CoreError>> {
        Box::pin(async move { self.open().await?.playlists().await })
    }

    fn write_playlist<'a>(&'a self, change: &'a PlaylistWrite) -> BoxFut<'a, Result<RemotePlaylist, CoreError>> {
        Box::pin(async move { self.open().await?.write_playlist(change).await })
    }

    fn report<'a>(&'a self, event: &'a PlaybackReport) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move { self.open().await?.report(event).await })
    }

    fn similar<'a>(&'a self, item: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<SimilarItem>, CoreError>> {
        Box::pin(async move { self.open().await?.similar(item, limit).await })
    }
}

/// The sources of an engine that is still being put together: likes and sound are needed before they exist.
#[derive(Default)]
pub(super) struct Later {
    ready: OnceLock<(Arc<ProviderSet>, Arc<Publishers>)>,
    #[cfg(not(target_family = "wasm"))]
    cache: OnceLock<Arc<au_audio::bytes::SongCache>>,
}

impl Later {
    pub(super) fn fill(&self, cx: &EngineCx) {
        #[cfg(not(target_family = "wasm"))]
        let _ = self.cache.set(cx.state());
        let _ = self.ready.set((cx.providers.clone(), cx.slices.clone()));
    }

    /// The source whose server this address belongs to.
    fn owner(&self, address: &str) -> Option<SourceId> {
        let origin = Url::parse(address).ok()?.origin();
        let (_, slices) = self.ready.get()?;
        let sources = slices.sources.get();
        let owner = sources.sources.iter().find(|status| {
            let base = status.config.base_url.as_deref().and_then(|base| Url::parse(base).ok());
            base.is_some_and(|base| base.origin() == origin)
        });
        owner.map(|status| status.config.id)
    }
}

/// Files and streams. A stream follows the certificate rules of the server it comes from.
pub(super) struct Sound {
    pub net: Arc<Net>,
    pub rt: Arc<dyn Runtime>,
    /// Where a stream is kept while it plays.
    pub spill: PathBuf,
    pub sources: Arc<Later>,
    /// Where data costs nothing, songs are loaded to their end.
    pub network: watch::Receiver<Network>,
    pub hungry: Arc<Hungry>,
}

impl Sound {
    fn streams(&self, source: &StreamSource) -> Streams {
        let mut streams = Streams::new(self.net.clone(), self.spill.clone(), self.rt.clone());
        if let StreamSource::Http { url, .. } = source
            && let Some(owner) = self.sources.owner(url.expose())
        {
            streams = streams.with_source(owner);
        }
        if *self.network.borrow() != Network::Metered {
            streams = streams.whole(self.hungry.clone());
        }
        streams
    }
}

impl ByteOpener for Sound {
    fn open(&self, source: StreamSource) -> BoxFut<'static, Result<Opened, CoreError>> {
        self.streams(&source).open(source)
    }

    #[cfg(not(target_family = "wasm"))]
    fn open_song(&self, item: &au_contracts::audio::PlayItem) -> BoxFut<'static, Result<Opened, CoreError>> {
        let source = item.source.clone();
        let Some(cache) = self.sources.cache.get() else {
            return self.open(source);
        };
        if let StreamSource::Blob { key } = &source {
            let result = cache.open(key);
            return Box::pin(async move { result });
        }
        let mut streams = self.streams(&source).duration(item.duration_ms);
        if cache.in_memory() {
            streams = streams.in_memory(cache.clone(), item.token);
        }
        streams.open(source)
    }
}

impl Providers for Later {
    fn get(&self, id: SourceId) -> Option<Arc<dyn MediaProvider>> {
        self.ready.get()?.0.get(id)
    }

    fn enabled(&self) -> Vec<Arc<dyn MediaProvider>> {
        self.ready.get().map(|(open, _)| open.enabled()).unwrap_or_default()
    }
}

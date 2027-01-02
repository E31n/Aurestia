//! Lobby pictures and short sounds. Pass a directory under the app's data root, including in the browser.
//! The engine resolves the playing cover, built-in ids and skin sound names against its current assets.

mod cache;
mod frames;
mod html;
mod media;
mod resolve;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use au_contracts::home::{ArtPreview, ArtProblem, ArtRef, ArtState, SoundRef};
use au_contracts::platform::{Files, Network, Platform};
use au_contracts::rt::Runtime;
use au_store::media::MediaRepo;
use futures_util::future::{Either, select};
use tokio::sync::watch;
use url::Url;

use crate::http::Net;

/// A slow host still brings its picture. The lobby shows the backup meanwhile.
const LINK_MS: u64 = 45_000;
const IMAGE_BYTES: u64 = 32 * 1024 * 1024;
const SOUND_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone)]
pub struct ArtConfig {
    pub zerochan_user: String,
    /// Base URL of the optional CON-01 relay.
    pub relay: Option<Url>,
    pub cache_bytes: u64,
}

impl Default for ArtConfig {
    fn default() -> Self {
        Self {
            zerochan_user: String::new(),
            relay: None,
            cache_bytes: 256 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Picture(u32),
    Sound,
}

impl Kind {
    fn limit(self) -> u64 {
        match self {
            Self::Picture(_) => IMAGE_BYTES,
            Self::Sound => SOUND_BYTES,
        }
    }

    fn validate(self, bytes: Vec<u8>) -> Result<media::Media, ArtProblem> {
        match self {
            Self::Picture(side) => media::picture(bytes, side),
            Self::Sound => media::sound(bytes),
        }
    }
}

#[derive(Clone)]
pub struct ArtLoader {
    net: Arc<Net>,
    files: Arc<dyn Files>,
    platform: Option<Arc<dyn Platform>>,
    repo: MediaRepo,
    rt: Arc<dyn Runtime>,
    network: watch::Receiver<Network>,
    dir: String,
    config: ArtConfig,
    pins: Arc<Mutex<BTreeSet<String>>>,
    writer: Arc<tokio::sync::Mutex<()>>,
}

impl ArtLoader {
    pub fn new(
        net: Arc<Net>,
        files: Arc<dyn Files>,
        repo: MediaRepo,
        rt: Arc<dyn Runtime>,
        network: watch::Receiver<Network>,
        dir: String,
        config: ArtConfig,
    ) -> Self {
        Self {
            net,
            files,
            platform: None,
            repo,
            rt,
            network,
            dir: dir.trim_end_matches(['/', '\\']).to_owned(),
            config,
            pins: Arc::default(),
            writer: Arc::default(),
        }
    }

    /// Where files that somebody picked outside the app's folders are read.
    #[must_use]
    pub fn with_platform(mut self, platform: Arc<dyn Platform>) -> Self {
        self.platform = Some(platform);
        self
    }

    /// Replace the set of extra pins. The repository always protects saved presets too.
    pub fn pin(&self, urls: &[String]) {
        *self.pins.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = urls.iter().cloned().collect();
    }

    pub fn load(&self, art: &ArtRef, display_px: u32) -> watch::Receiver<ArtState> {
        let fallback = match art {
            ArtRef::Link { fallback, .. } => fallback.clone(),
            ArtRef::Builtin { id } => id.clone(),
            _ => "dawn-relay".to_owned(),
        };
        let (tx, rx) = watch::channel(ArtState::Loading {
            fallback: fallback.clone(),
        });
        let art = art.clone();
        let this = self.clone();
        let kind = Kind::Picture(display_px.saturating_mul(2).clamp(1, 8192));
        self.rt
            .spawn(
                "load-art",
                Box::pin(async move {
                    let result = match art {
                        ArtRef::Link { url, .. } => {
                            this.load_link(&url, kind, &fallback, &tx).await;
                            return;
                        }
                        ArtRef::File { path } => this.picked(&path, kind).await,
                        _ => Err(ArtProblem::NotFound),
                    };
                    let _ = tx.send(match result {
                        Ok(copy) => copy.ready(),
                        Err(reason) => ArtState::Fallback { id: fallback, reason },
                    });
                }),
            )
            .detach();
        rx
    }

    pub async fn preview(&self, link: &str) -> Result<ArtPreview, ArtProblem> {
        Ok(self.get(link, Kind::Picture(8192)).await?.preview())
    }

    pub async fn sound(&self, sound: &SoundRef) -> Result<String, ArtProblem> {
        match sound {
            SoundRef::Link { url } => Ok(self.get(url, Kind::Sound).await?.entry.path),
            SoundRef::File { path } => Ok(self.picked(path, Kind::Sound).await?.entry.path),
            _ => Err(ArtProblem::NotFound),
        }
    }

    async fn get(&self, url: &str, kind: Kind) -> Result<cache::Stored, ArtProblem> {
        if let Some(copy) = self.cached(url, kind).await {
            if copy.stale(self.rt.unix_ms()) && *self.network.borrow() != Network::Offline {
                let this = self.clone();
                let old = copy.entry.clone();
                self.rt
                    .spawn(
                        "refresh-art",
                        Box::pin(async move {
                            let _ = this.download(&old.url, kind, Some(&old)).await;
                        }),
                    )
                    .detach();
            }
            return Ok(copy);
        }
        self.download(url, kind, None).await
    }

    async fn load_link(&self, url: &str, kind: Kind, fallback: &str, tx: &watch::Sender<ArtState>) {
        let mut network = self.network.clone();
        let cached = self.cached(url, kind).await;
        if let Some(copy) = &cached
            && (tx.send(copy.ready()).is_err() || !copy.stale(self.rt.unix_ms()))
        {
            return;
        }
        loop {
            let offline = *network.borrow_and_update() == Network::Offline;
            let previous = cached.as_ref().map(|copy| &copy.entry);
            let result = if offline {
                Err(ArtProblem::Offline)
            } else {
                self.download(url, kind, previous).await
            };
            match result {
                Ok(copy) => {
                    if previous.is_none_or(|old| old.path != copy.entry.path) {
                        let _ = tx.send(copy.ready());
                    }
                    return;
                }
                Err(reason) => {
                    if cached.is_none()
                        && tx
                            .send(ArtState::Fallback {
                                id: fallback.to_owned(),
                                reason,
                            })
                            .is_err()
                    {
                        return;
                    }
                    if reason != ArtProblem::Offline {
                        return;
                    }
                }
            }
            // No polling while offline, and no orphan task if the scene has been replaced.
            if !matches!(
                select(Box::pin(network.changed()), Box::pin(tx.closed())).await,
                Either::Left((Ok(()), _))
            ) {
                return;
            }
        }
    }

    async fn download(
        &self,
        url: &str,
        kind: Kind,
        previous: Option<&au_store::media::ArtCacheEntry>,
    ) -> Result<cache::Stored, ArtProblem> {
        if *self.network.borrow() == Network::Offline {
            return Err(ArtProblem::Offline);
        }
        let request = async {
            if let Some(old) = previous {
                let image = resolve::parse(old.image_url.as_deref().unwrap_or(url))?;
                let response = self.fetch(image, kind.limit(), old.etag.as_deref()).await?;
                Ok(resolve::Resolved {
                    response,
                    page: old.page_url.clone(),
                })
            } else if matches!(kind, Kind::Sound) {
                let response = self.fetch(resolve::parse(url)?, SOUND_BYTES, None).await?;
                Ok(resolve::Resolved { response, page: None })
            } else {
                self.resolve(url).await
            }
        };
        // Include redirects, the metadata page and its image in one deadline.
        let resolved = match select(Box::pin(request), self.rt.sleep_ms(LINK_MS)).await {
            Either::Left((result, _)) => result?,
            Either::Right(_) => return Err(ArtProblem::Offline),
        };
        self.store(url, kind, resolved.response, resolved.page, previous).await
    }
}

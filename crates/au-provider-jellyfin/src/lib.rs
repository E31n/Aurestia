//! Music from Jellyfin.
//!
//! Scanning, playing, covers, favourites, playlists, lyrics, playback reports and similar tracks follow the Jellyfin
//! 10.11 API. Jellyfin has no star rating for music, so `set_rating` stays unsupported.

mod auth;
mod client;
mod config;
mod cover;
mod dto;
mod health;
mod likes;
mod lyrics;
mod map;
mod playlists;
mod report;
mod scan;
mod search;
mod similar;
mod stream;
mod time;

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::lyrics::RawLyrics;
use au_contracts::platform::Secret;
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, PlaybackReport, PlaylistWrite, RemotePlaylist, RemoteTrack, ScanSink,
    SimilarItem, SourceConfig, SourceKind, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};
use au_net::http::Net;
use tokio::sync::Mutex;

pub use self::auth::Login;

use self::config::Config;

pub(crate) struct AuthState {
    pub(crate) password: Option<Secret>,
    pub(crate) token: Option<Secret>,
    pub(crate) user_id: Option<String>,
}

pub struct JellyfinProvider {
    pub(crate) id: SourceId,
    pub(crate) config: Config,
    pub(crate) net: Arc<Net>,
    pub(crate) rt: Arc<dyn Runtime>,
    pub(crate) auth: Mutex<AuthState>,
    pub(crate) report: Mutex<report::Sessions>,
}

impl JellyfinProvider {
    /// Builds a provider from the user's password. The login happens once, on the first request; only the token is
    /// kept afterwards. To keep the new token in the secret store, call [`JellyfinProvider::login`] first and build
    /// the provider from its token with [`JellyfinProvider::with_token`].
    pub fn new(
        cfg: SourceConfig,
        secret: Option<Secret>,
        net: Arc<Net>,
        rt: Arc<dyn Runtime>,
    ) -> Result<Self, CoreError> {
        let id = cfg.id;
        let config = Config::from_source(&cfg)?;
        if config.username.is_none() {
            return Err(invalid(id, "a Jellyfin source needs a user name"));
        }
        let password = secret.ok_or_else(|| {
            CoreError::new(ErrorCode::Unauthorized, "a Jellyfin source needs a password").from_source(id)
        })?;
        let user_id = config.user_id.clone();
        Ok(Self {
            id,
            config,
            net,
            rt,
            auth: Mutex::new(AuthState {
                password: Some(password),
                token: None,
                user_id,
            }),
            report: Mutex::new(report::Sessions::default()),
        })
    }

    /// Builds a provider from a token returned by [`JellyfinProvider::login`] or kept from an earlier run.
    pub fn with_token(
        cfg: SourceConfig,
        token: Secret,
        net: Arc<Net>,
        rt: Arc<dyn Runtime>,
    ) -> Result<Self, CoreError> {
        let id = cfg.id;
        let config = Config::from_source(&cfg)?;
        if token.expose().trim().is_empty() {
            return Err(CoreError::new(ErrorCode::Unauthorized, "a Jellyfin token is empty").from_source(id));
        }
        let user_id = config.user_id.clone();
        Ok(Self {
            id,
            config,
            net,
            rt,
            auth: Mutex::new(AuthState {
                password: None,
                token: Some(token),
                user_id,
            }),
            report: Mutex::new(report::Sessions::default()),
        })
    }

    /// Uses the user name and password once and returns the token and user id, so the caller can keep the token in
    /// the secret store and the user id in `SourceConfig.options["userId"]`. The contract's provider construction has
    /// no way to hand a new token back; this function is the way.
    pub async fn login(cfg: &SourceConfig, password: &Secret, net: &Net) -> Result<Login, CoreError> {
        let config = Config::from_source(cfg)?;
        auth::perform_login(&config, cfg.id, password, net).await
    }
}

pub(crate) fn invalid(id: SourceId, message: &str) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message).from_source(id)
}

impl MediaProvider for JellyfinProvider {
    fn source(&self) -> SourceId {
        self.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Jellyfin
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::INDEXABLE
            | Capabilities::LIVE_SEARCH
            | Capabilities::LIKES
            | Capabilities::PLAYLISTS_READ
            | Capabilities::PLAYLISTS_WRITE
            | Capabilities::LYRICS
            | Capabilities::WORD_LYRICS
            | Capabilities::SIMILAR
            | Capabilities::REPORT
            | Capabilities::TRANSCODE
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(async move { health::health(self).await })
    }

    fn scan<'a>(
        &'a self,
        since: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async move { scan::run(self, since, sink).await })
    }

    fn resolve<'a>(&'a self, item: &'a str, request: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(async move { stream::resolve(self, item, request).await })
    }

    fn search<'a>(&'a self, query: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<RemoteTrack>, CoreError>> {
        Box::pin(async move { search::search(self, query, limit).await })
    }

    fn libraries(&self) -> BoxFut<'_, Result<au_contracts::provider::MusicLibraries, CoreError>> {
        Box::pin(async move {
            let auth = self.auth_info().await?;
            Ok(self
                .all_music_views(&auth)
                .await?
                .into_iter()
                .filter_map(|view| {
                    let id = view.id?;
                    let name = view
                        .name
                        .filter(|name| !name.trim().is_empty())
                        .unwrap_or_else(|| id.clone());
                    Some((id, name))
                })
                .collect())
        })
    }

    fn artist_bio<'a>(&'a self, name: &'a str) -> BoxFut<'a, Result<Option<String>, CoreError>> {
        Box::pin(cover::bio(self, name))
    }

    fn artist_pictures(&self) -> BoxFut<'_, Result<std::collections::BTreeMap<String, String>, CoreError>> {
        Box::pin(cover::artists(self))
    }

    fn cover<'a>(&'a self, key: &'a str, px: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        Box::pin(async move { cover::cover(self, key, px).await })
    }

    fn lyrics<'a>(&'a self, item: &'a str) -> BoxFut<'a, Result<Vec<RawLyrics>, CoreError>> {
        Box::pin(async move { lyrics::lyrics(self, item).await })
    }

    fn set_liked<'a>(&'a self, item: &'a str, liked: bool) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move { likes::set_liked(self, item, liked).await })
    }

    fn set_rating<'a>(&'a self, item: &'a str, rating: Option<u8>) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move { likes::set_rating(self, item, rating).await })
    }

    fn playlists(&self) -> BoxFut<'_, Result<Vec<RemotePlaylist>, CoreError>> {
        Box::pin(async move { playlists::playlists(self).await })
    }

    fn write_playlist<'a>(&'a self, change: &'a PlaylistWrite) -> BoxFut<'a, Result<RemotePlaylist, CoreError>> {
        Box::pin(async move { playlists::write_playlist(self, change).await })
    }

    fn report<'a>(&'a self, event: &'a PlaybackReport) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move { report::report(self, event).await })
    }

    fn similar<'a>(&'a self, item: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<SimilarItem>, CoreError>> {
        Box::pin(async move { similar::similar(self, item, limit).await })
    }
}

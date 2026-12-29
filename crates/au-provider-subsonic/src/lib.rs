//! Music from Navidrome and other Subsonic servers.

mod auth;
mod client;
mod cover;
mod libraries;
mod likes;
mod lyrics;
mod mapping;
mod model;
mod playlists;
mod reply;
mod report;
mod scan;
mod search;
mod similar;
mod stream;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::lyrics::RawLyrics;
use au_contracts::platform::Secret;
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, PlaybackReport, PlaylistWrite, RemotePlaylist, RemoteTrack, ScanSink,
    SimilarItem, SourceConfig, SourceKind, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};
use au_net::http::Net;
use url::Url;

use crate::client::State;

/// A Subsonic or OpenSubsonic server, such as Navidrome.
pub struct SubsonicProvider {
    libraries: Result<Option<Vec<String>>, CoreError>,
    id: SourceId,
    base: Option<Url>,
    username: Option<String>,
    secret: Option<Secret>,
    api_key_mode: bool,
    net: Arc<Net>,
    rt: Arc<dyn Runtime>,
    state: Mutex<State>,
}

impl SubsonicProvider {
    /// `secret` is the password or, when `username` is empty or the server offers API key login, the API key.
    pub fn new(cfg: SourceConfig, secret: Option<Secret>, net: Arc<Net>, rt: Arc<dyn Runtime>) -> Self {
        let libraries = cfg.library_ids();
        let base = parse_base(cfg.base_url.as_deref());
        if let (Some(url), Some(fingerprint)) = (
            &base,
            cfg.options
                .get("certificateSha256")
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty()),
        ) && let Some(host) = url.host_str()
        {
            net.accept_certificate(au_contracts::platform::Service::Source(cfg.id), host, fingerprint);
        }
        let username = cfg
            .username
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let api_key_mode = cfg
            .options
            .get("apiKey")
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
            || username.is_none()
            || secret.as_ref().is_some_and(|value| value.expose().starts_with("nds_"));
        Self {
            libraries,
            id: cfg.id,
            base,
            username,
            secret,
            api_key_mode,
            net,
            rt,
            state: Mutex::new(State::default()),
        }
    }
}

fn parse_base(raw: Option<&str>) -> Option<Url> {
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }
    let parsed = match Url::parse(raw) {
        Ok(url) => url,
        Err(_) if !raw.contains("://") => Url::parse(&format!("https://{raw}")).ok()?,
        Err(_) => return None,
    };
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host().is_none() {
        return None;
    }
    let mut clean = parsed;
    clean.set_query(None);
    clean.set_fragment(None);
    let _ = clean.set_username("");
    let _ = clean.set_password(None);
    Some(clean)
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl MediaProvider for SubsonicProvider {
    fn source(&self) -> SourceId {
        self.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Subsonic
    }

    fn capabilities(&self) -> Capabilities {
        lock(&self.state).capabilities
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(async move { client::health(self).await })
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
        Box::pin(self.music_folders())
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

//! One Subsonic API call: parameters, authentication, replies and errors.

use std::collections::{BTreeMap, VecDeque};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Service;
use au_contracts::provider::{Capabilities, Health};
use au_net::http::{Body, Method, Request, Response, Retry};
use url::Url;

use crate::mapping::{TrackInfo, track_info};
use crate::model::{Reply, Song};
use crate::reply::{invalid_address, is_not_subsonic, parse_reply};
use crate::{SubsonicProvider, auth, lock};

const API_VERSION: &str = "1.16.1";
const CLIENT_NAME: &str = "Aurestia";
const MAX_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_QUERY_BYTES: usize = 2048;

// The store owns the library. This only saves a getSong round trip for recent items.
const RECENT_TRACKS: usize = 256;

pub(crate) struct State {
    pub(crate) extensions: Extensions,
    pub(crate) extensions_known: bool,
    pub(crate) capabilities: Capabilities,
    pub(crate) counter: u64,
    tracks: BTreeMap<String, TrackInfo>,
    insertion_order: VecDeque<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            extensions: Extensions::default(),
            extensions_known: false,
            capabilities: server_capabilities(Extensions::default()),
            counter: 0,
            tracks: BTreeMap::new(),
            insertion_order: VecDeque::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Extensions {
    pub(crate) form_post: bool,
    pub(crate) api_key_auth: bool,
    pub(crate) transcode_offset: bool,
    pub(crate) transcoding: bool,
    pub(crate) song_lyrics: bool,
    pub(crate) song_lyrics_v2: bool,
    pub(crate) sonic_similarity: bool,
    pub(crate) playback_report: bool,
}

impl State {
    fn remember(&mut self, song: &Song) {
        if song.id.is_empty() || song.id.len() > MAX_QUERY_BYTES || song.suffix.as_ref().is_some_and(|s| s.len() > 64) {
            return;
        }
        if self.tracks.insert(song.id.clone(), track_info(song)).is_none() {
            self.insertion_order.push_back(song.id.clone());
            if self.insertion_order.len() > RECENT_TRACKS
                && let Some(oldest) = self.insertion_order.pop_front()
            {
                self.tracks.remove(&oldest);
            }
        }
    }
}

impl Extensions {
    fn from_reply(reply: &Reply) -> Self {
        let mut extensions = Self::default();
        for extension in &reply.open_subsonic_extensions {
            if extension.name.eq_ignore_ascii_case("formPost") {
                extensions.form_post = true;
            } else if extension.name.eq_ignore_ascii_case("apiKeyAuthentication") {
                extensions.api_key_auth = true;
            } else if extension.name.eq_ignore_ascii_case("transcodeOffset") {
                extensions.transcode_offset = true;
            } else if extension.name.eq_ignore_ascii_case("transcoding") {
                extensions.transcoding = true;
            } else if extension.name.eq_ignore_ascii_case("songLyrics") {
                extensions.song_lyrics = true;
                extensions.song_lyrics_v2 = extension.versions.contains(&2);
            } else if extension.name.eq_ignore_ascii_case("sonicSimilarity") {
                extensions.sonic_similarity = true;
            } else if extension.name.eq_ignore_ascii_case("playbackReport") {
                extensions.playback_report = true;
            }
        }
        extensions
    }
}

pub(crate) fn base_capabilities() -> Capabilities {
    Capabilities::INDEXABLE | Capabilities::LIVE_SEARCH | Capabilities::TRANSCODE
}

pub(crate) fn server_capabilities(extensions: Extensions) -> Capabilities {
    let mut capabilities = base_capabilities()
        | Capabilities::LIKES
        | Capabilities::RATINGS
        | Capabilities::PLAYLISTS_READ
        | Capabilities::PLAYLISTS_WRITE
        | Capabilities::SIMILAR
        | Capabilities::REPORT;
    if extensions.song_lyrics {
        capabilities |= Capabilities::LYRICS;
    }
    if extensions.song_lyrics_v2 {
        capabilities |= Capabilities::WORD_LYRICS;
    }
    capabilities
}

pub(crate) async fn health(provider: &SubsonicProvider) -> Result<Health, CoreError> {
    let started = provider.rt.mono_ms();
    let refreshed = provider.load_extensions_unauthenticated().await?;
    if let Some(extensions) = refreshed {
        provider.set_extensions(extensions);
    }
    let reply = provider.call_json("ping", &[]).await?;
    if refreshed.is_none() {
        match provider.load_extensions_authenticated().await? {
            Some(extensions) => provider.set_extensions(extensions),
            None => provider.set_extensions(Extensions::default()),
        }
    }
    let server_name = reply
        .server_type
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("Subsonic")
        .to_owned();
    let server_version = reply
        .server_version
        .as_deref()
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .map(str::to_owned);
    let elapsed = provider.rt.mono_ms().saturating_sub(started);
    let latency_ms = u32::try_from(elapsed).unwrap_or(u32::MAX);
    Ok(Health {
        latency_ms,
        server_name,
        server_version,
        capabilities: provider.capabilities_snapshot(),
        warning: None,
    })
}

impl SubsonicProvider {
    pub(crate) fn extensions_snapshot(&self) -> (Extensions, bool) {
        let state = lock(&self.state);
        (state.extensions, state.extensions_known)
    }

    pub(crate) fn extensions_known(&self) -> bool {
        lock(&self.state).extensions_known
    }

    pub(crate) fn set_extensions(&self, extensions: Extensions) {
        let mut state = lock(&self.state);
        state.extensions = extensions;
        state.extensions_known = true;
        state.capabilities = server_capabilities(extensions);
    }

    pub(crate) fn capabilities_snapshot(&self) -> Capabilities {
        lock(&self.state).capabilities
    }

    pub(crate) async fn ensure_extensions(&self) {
        if self.extensions_known() {
            return;
        }
        match self.load_extensions_unauthenticated().await {
            Ok(Some(extensions)) => self.set_extensions(extensions),
            Ok(None) => match self.load_extensions_authenticated().await {
                Ok(Some(extensions)) => self.set_extensions(extensions),
                Ok(None) => self.set_extensions(Extensions::default()),
                Err(_) => {}
            },
            Err(_) => {}
        }
    }

    pub(crate) fn remember_song(&self, song: &Song) {
        lock(&self.state).remember(song);
    }

    pub(crate) fn cached_track(&self, item: &str) -> Option<TrackInfo> {
        lock(&self.state).tracks.get(item).cloned()
    }

    fn next_seed(&self) -> u64 {
        let mut state = lock(&self.state);
        state.counter = state.counter.wrapping_add(1);
        let time = self.rt.unix_ms() as u64;
        let mono = self.rt.mono_ms();
        time.rotate_left(17) ^ mono.rotate_left(41) ^ state.counter.wrapping_mul(0x9e37_79b9_7f4a_7c15)
    }

    pub(crate) fn endpoint(&self, method: &str) -> Result<Url, CoreError> {
        let base = self.base.as_ref().ok_or_else(|| invalid_address(self.id))?;
        let text = format!("{}/rest/{method}.view", base.as_str().trim_end_matches('/'));
        Url::parse(&text).map_err(|_| invalid_address(self.id))
    }

    fn auth_style(&self, extensions: Extensions, known: bool) -> Result<auth::AuthStyle, CoreError> {
        if self.api_key_mode && (extensions.api_key_auth || !known) {
            Ok(auth::AuthStyle::ApiKey)
        } else if self.username.is_some() {
            Ok(auth::AuthStyle::Token)
        } else {
            Err(CoreError::new(
                ErrorCode::Unauthorized,
                "the server does not offer API key authentication",
            )
            .from_source(self.id))
        }
    }

    fn add_auth(
        &self,
        params: &mut Vec<(String, String)>,
        extensions: Extensions,
        known: bool,
    ) -> Result<(), CoreError> {
        let secret = self.secret.as_ref().ok_or_else(|| {
            CoreError::new(
                ErrorCode::Unauthorized,
                "no password or API key is saved for this source",
            )
            .from_source(self.id)
        })?;
        match self.auth_style(extensions, known)? {
            auth::AuthStyle::ApiKey => {
                params.push(("apiKey".to_owned(), secret.expose().to_owned()));
            }
            auth::AuthStyle::Token => {
                let username = self.username.as_deref().ok_or_else(|| {
                    CoreError::new(
                        ErrorCode::Unauthorized,
                        "the server does not offer API key authentication",
                    )
                    .from_source(self.id)
                })?;
                let seed = self.next_seed();
                let salt = auth::salt(seed);
                let token = auth::token(secret.expose(), &salt);
                params.push(("u".to_owned(), username.to_owned()));
                params.push(("t".to_owned(), token));
                params.push(("s".to_owned(), salt));
            }
        }
        Ok(())
    }

    fn build_params(
        &self,
        extra: &[(&str, &str)],
        with_auth: bool,
        extensions: Extensions,
        known: bool,
    ) -> Result<Vec<(String, String)>, CoreError> {
        let owned = extra
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        self.build_params_owned(owned, with_auth, extensions, known)
    }

    fn build_params_owned(
        &self,
        extra: Vec<(String, String)>,
        with_auth: bool,
        extensions: Extensions,
        known: bool,
    ) -> Result<Vec<(String, String)>, CoreError> {
        let mut params = vec![
            ("v".to_owned(), API_VERSION.to_owned()),
            ("c".to_owned(), CLIENT_NAME.to_owned()),
            ("f".to_owned(), "json".to_owned()),
        ];
        params.extend(extra);
        if with_auth {
            self.add_auth(&mut params, extensions, known)?;
        }
        Ok(params)
    }

    pub(crate) async fn send(
        &self,
        method: &str,
        extra: &[(&str, &str)],
        with_auth: bool,
    ) -> Result<Response, CoreError> {
        let (extensions, known) = self.extensions_snapshot();
        let params = self.build_params(extra, with_auth, extensions, known)?;
        let form_post = should_form_post(known, extensions, &params);
        self.send_raw(method, params, form_post).await
    }

    async fn send_owned(
        &self,
        method: &str,
        extra: Vec<(String, String)>,
        with_auth: bool,
    ) -> Result<Response, CoreError> {
        let (extensions, known) = self.extensions_snapshot();
        let params = self.build_params_owned(extra, with_auth, extensions, known)?;
        let form_post = should_form_post(known, extensions, &params);
        self.send_raw(method, params, form_post).await
    }

    async fn send_raw(
        &self,
        method: &str,
        params: Vec<(String, String)>,
        form_post: bool,
    ) -> Result<Response, CoreError> {
        tracing::debug!(source = self.id.0, method, "subsonic request");
        let mut url = self.endpoint(method)?;
        let encoded = encode_params(&params);
        let (http_method, body) = if form_post {
            (Method::Post, Some(encoded))
        } else {
            url.set_query(Some(&encoded));
            (Method::Get, None)
        };
        let mut request = Request::new(http_method, url, Service::Source(self.id));
        request.max_bytes = Some(MAX_RESPONSE_BYTES);
        if let Some(encoded) = body {
            request
                .headers
                .insert("content-type", "application/x-www-form-urlencoded");
            request.body = Body::text(encoded);
            request.retry = Retry::default().idempotent();
        }
        self.net.send(request).await.map_err(|error| error.from_source(self.id))
    }

    pub(crate) async fn post_json(
        &self,
        method: &str,
        extra: &[(&str, &str)],
        json_body: &str,
    ) -> Result<Response, CoreError> {
        let (extensions, known) = self.extensions_snapshot();
        let params = self.build_params(extra, true, extensions, known)?;
        let mut url = self.endpoint(method)?;
        url.set_query(Some(&encode_params(&params)));
        let mut request = Request::new(Method::Post, url, Service::Source(self.id));
        request.headers.insert("content-type", "application/json");
        request.body = Body::text(json_body.to_owned());
        request.max_bytes = Some(MAX_RESPONSE_BYTES);
        request.retry = Retry::default().idempotent();
        tracing::debug!(source = self.id.0, method, "subsonic request");
        self.net.send(request).await.map_err(|error| error.from_source(self.id))
    }

    pub(crate) async fn call_json(&self, method: &str, extra: &[(&str, &str)]) -> Result<Reply, CoreError> {
        let response = self.send(method, extra, true).await?;
        parse_reply(&response, self.id)
    }

    pub(crate) async fn api_json(&self, method: &str, extra: &[(&str, &str)]) -> Result<Reply, CoreError> {
        self.ensure_extensions().await;
        self.call_json(method, extra).await
    }

    pub(crate) async fn api_json_owned(&self, method: &str, extra: Vec<(String, String)>) -> Result<Reply, CoreError> {
        self.ensure_extensions().await;
        let response = self.send_owned(method, extra, true).await?;
        parse_reply(&response, self.id)
    }

    pub(crate) fn stream_url(&self, method: &str, extra: &[(&str, &str)]) -> Result<Url, CoreError> {
        let (extensions, known) = self.extensions_snapshot();
        let params = self.build_params(extra, true, extensions, known)?;
        let mut url = self.endpoint(method)?;
        url.set_query(Some(&encode_params(&params)));
        Ok(url)
    }

    async fn load_extensions_unauthenticated(&self) -> Result<Option<Extensions>, CoreError> {
        let params = self.build_params(&[], false, Extensions::default(), false)?;
        let response = match self.send_raw("getOpenSubsonicExtensions", params, false).await {
            Ok(response) => response,
            Err(error) => return extensions_transport_error(error),
        };
        self.extensions_from_response(&response)
    }

    async fn load_extensions_authenticated(&self) -> Result<Option<Extensions>, CoreError> {
        let response = match self.send("getOpenSubsonicExtensions", &[], true).await {
            Ok(response) => response,
            Err(error) => return extensions_transport_error(error),
        };
        self.extensions_from_response(&response)
    }

    fn extensions_from_response(&self, response: &Response) -> Result<Option<Extensions>, CoreError> {
        match parse_reply(response, self.id) {
            Ok(reply) => Ok(Some(Extensions::from_reply(&reply))),
            Err(error) => {
                if error.code == ErrorCode::Corrupt || is_not_subsonic(&error) {
                    Err(error)
                } else {
                    Ok(None)
                }
            }
        }
    }
}

fn extensions_transport_error(error: CoreError) -> Result<Option<Extensions>, CoreError> {
    match &error.code {
        ErrorCode::Offline
        | ErrorCode::Timeout
        | ErrorCode::RateLimited { .. }
        | ErrorCode::Certificate { .. }
        | ErrorCode::BlockedByBrowser => Err(error),
        _ => Ok(None),
    }
}

fn should_form_post(known: bool, extensions: Extensions, params: &[(String, String)]) -> bool {
    (known && extensions.form_post) || encode_params(params).len() > MAX_QUERY_BYTES
}

fn encode_params(params: &[(String, String)]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in params {
        serializer.append_pair(key.as_str(), value.as_str());
    }
    serializer.finish()
}

#[cfg(test)]
mod tests {
    use super::{RECENT_TRACKS, Song, State};

    #[test]
    fn scan_keeps_only_recent_stream_hints() {
        let mut state = State::default();
        for n in 0..=RECENT_TRACKS {
            let song = Song {
                id: n.to_string(),
                ..Song::default()
            };
            state.remember(&song);
            state.remember(&song);
        }
        assert_eq!(state.tracks.len(), RECENT_TRACKS);
        assert_eq!(state.insertion_order.len(), RECENT_TRACKS);
        assert!(!state.tracks.contains_key("0"));
        assert!(state.tracks.contains_key(&RECENT_TRACKS.to_string()));
    }
}

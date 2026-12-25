//! The Last.fm API: signed requests, browser login, scrobbles and the now-playing line.

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::{Private, Secret, Service};
use au_net::http::{Body, Method, Net, Request, Retry};
use md5::{Digest, Md5};
use serde_json::Value;
use url::Url;

use crate::account::Account;
use crate::play::Play;
use crate::queue::LASTFM_BATCH;

const API: &str = "https://ws.audioscrobbler.com/2.0/";
const AUTH: &str = "https://www.last.fm/api/auth/";
const MAX_RESPONSE_BYTES: u64 = 512 * 1024;
const PENDING_TOKEN: u64 = 14;

/// The application's own Last.fm API account. A build without it hides Last.fm.
#[derive(Clone)]
pub struct LastFmApp {
    api_key: String,
    api_secret: String,
}

impl LastFmApp {
    pub fn new(api_key: impl Into<String>, api_secret: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            api_secret: api_secret.into(),
        }
    }

    /// The key and secret from the environment at build time.
    pub fn built_in() -> Option<Self> {
        let api_key = option_env!("AU_LASTFM_API_KEY")?;
        let api_secret = option_env!("AU_LASTFM_API_SECRET")?;
        if api_key.is_empty() || api_secret.is_empty() {
            return None;
        }
        Some(Self::new(api_key, api_secret))
    }
}

/// Talks to Last.fm with the application account and a user's session key.
#[derive(Clone)]
pub struct LastFm {
    app: LastFmApp,
    net: Arc<Net>,
}

impl LastFm {
    pub fn new(app: LastFmApp, net: Arc<Net>) -> Self {
        Self { app, net }
    }

    /// The Last.fm page where the user lets this application use their account.
    pub fn auth_url(&self, token: &str) -> Result<Private, CoreError> {
        let mut url = endpoint(AUTH)?;
        url.query_pairs_mut()
            .append_pair("api_key", &self.app.api_key)
            .append_pair("token", token);
        Ok(Private::new(url.to_string()))
    }

    /// Fetches an authorization token that the user approves in a browser.
    pub async fn request_token(&self) -> Result<String, CoreError> {
        let value = self.call_checked(Method::Get, "auth.getToken", Vec::new()).await?;
        value
            .get("token")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| CoreError::new(ErrorCode::Corrupt, "Last.fm answered with no token"))
    }

    /// Exchanges an approved token for a session. `Ok(None)`: the user has not agreed yet.
    pub async fn session(&self, token: &str) -> Result<Option<Account>, CoreError> {
        let params = vec![("token".to_owned(), token.to_owned())];
        match self.send(Method::Get, "auth.getSession", params).await {
            Ok(Ok(value)) => parse_session(&value).map(Some),
            Ok(Err(PENDING_TOKEN)) => Ok(None),
            Ok(Err(code)) => Err(api_error(code)),
            // Last.fm reports some of its errors with an HTTP failure status, and the body is then gone. An
            // unapproved token may be among them, so waiting keeps polling until the token expires.
            Err(error)
                if matches!(
                    error.code,
                    ErrorCode::Unauthorized | ErrorCode::PermissionDenied | ErrorCode::InvalidInput
                ) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// Sends one batch of finished scrobbles, with the time each play began.
    pub async fn scrobble(&self, session_key: &Secret, plays: &[Play]) -> Result<(), CoreError> {
        if plays.is_empty() {
            return Ok(());
        }
        if plays.len() > usize::try_from(LASTFM_BATCH).unwrap_or(usize::MAX) {
            return Err(CoreError::new(
                ErrorCode::InvalidInput,
                "too many scrobbles in one Last.fm request",
            ));
        }
        let mut params = vec![("sk".to_owned(), session_key.expose().to_owned())];
        for (index, play) in plays.iter().enumerate() {
            params.push((format!("artist[{index}]"), play.artist.clone()));
            params.push((format!("track[{index}]"), play.title.clone()));
            params.push((format!("timestamp[{index}]"), (play.started_at / 1000).to_string()));
            if let Some(album) = play.album.as_deref().filter(|album| !album.is_empty()) {
                params.push((format!("album[{index}]"), album.to_owned()));
            }
            if let Some(seconds) = whole_seconds(play.duration_ms) {
                params.push((format!("duration[{index}]"), seconds.to_string()));
            }
        }
        self.call_checked(Method::Post, "track.scrobble", params).await?;
        Ok(())
    }

    /// Tells Last.fm what the user began listening to. This is never queued or retried.
    pub async fn update_now_playing(&self, session_key: &Secret, play: &Play) -> Result<(), CoreError> {
        let mut params = vec![
            ("sk".to_owned(), session_key.expose().to_owned()),
            ("artist".to_owned(), play.artist.clone()),
            ("track".to_owned(), play.title.clone()),
        ];
        if let Some(album) = play.album.as_deref().filter(|album| !album.is_empty()) {
            params.push(("album".to_owned(), album.to_owned()));
        }
        if let Some(seconds) = whole_seconds(play.duration_ms) {
            params.push(("duration".to_owned(), seconds.to_string()));
        }
        self.call_checked(Method::Post, "track.updateNowPlaying", params)
            .await?;
        Ok(())
    }

    async fn call_checked(
        &self,
        method: Method,
        name: &str,
        params: Vec<(String, String)>,
    ) -> Result<Value, CoreError> {
        match self.send(method, name, params).await? {
            Ok(value) => Ok(value),
            Err(code) => Err(api_error(code)),
        }
    }

    /// `Ok(Err(code))` is an error code Last.fm put in the response body.
    async fn send(
        &self,
        method: Method,
        name: &str,
        params: Vec<(String, String)>,
    ) -> Result<Result<Value, u64>, CoreError> {
        let mut all: BTreeMap<String, String> = params.into_iter().collect();
        all.insert("method".to_owned(), name.to_owned());
        all.insert("api_key".to_owned(), self.app.api_key.clone());
        let api_sig = signature(&all, &self.app.api_secret);
        all.insert("api_sig".to_owned(), api_sig);
        all.insert("format".to_owned(), "json".to_owned());
        let encoded = encode_params(&all);
        let url = endpoint(API)?;
        let mut request = match method {
            Method::Get => {
                let mut url = url;
                url.set_query(Some(&encoded));
                Request::new(Method::Get, url, Service::LastFm)
            }
            _ => {
                let mut request = Request::new(Method::Post, url, Service::LastFm);
                request
                    .headers
                    .insert("content-type", "application/x-www-form-urlencoded");
                request.body = Body::text(encoded);
                request
            }
        };
        request.headers.insert("accept", "application/json");
        request.max_bytes = Some(MAX_RESPONSE_BYTES);
        request.retry = Retry::NONE;
        let response = self.net.send(request).await?;
        let value: Value = response.json()?;
        if let Some(code) = value.get("error").and_then(json_code) {
            return Ok(Err(code));
        }
        Ok(Ok(value))
    }
}

fn parse_session(value: &Value) -> Result<Account, CoreError> {
    let session = value
        .get("session")
        .ok_or_else(|| CoreError::new(ErrorCode::Corrupt, "Last.fm answered with no session"))?;
    let name = session
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| CoreError::new(ErrorCode::Corrupt, "Last.fm answered with no user name"))?;
    let key = session
        .get("key")
        .and_then(Value::as_str)
        .filter(|key| !key.is_empty())
        .ok_or_else(|| CoreError::new(ErrorCode::Corrupt, "Last.fm answered with no session key"))?;
    Ok(Account::new(name, Secret::new(key)))
}

fn json_code(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
}

fn whole_seconds(duration_ms: u32) -> Option<u32> {
    let seconds = duration_ms / 1000;
    (seconds > 0).then_some(seconds)
}

fn endpoint(text: &str) -> Result<Url, CoreError> {
    Url::parse(text).map_err(|_| CoreError::new(ErrorCode::Internal, "the Last.fm address is invalid"))
}

fn encode_params(params: &BTreeMap<String, String>) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (name, value) in params {
        serializer.append_pair(name, value);
    }
    serializer.finish()
}

/// The Last.fm `api_sig`: every parameter except `format` and `callback`, sorted by name, written as name and value
/// beside each other, then the secret, hashed with MD5 into lowercase hex.
pub fn signature(params: &BTreeMap<String, String>, secret: &str) -> String {
    let mut hasher = Md5::new();
    for (name, value) in params {
        if matches!(name.as_str(), "format" | "callback" | "api_sig") {
            continue;
        }
        hasher.update(name.as_bytes());
        hasher.update(value.as_bytes());
    }
    hasher.update(secret.as_bytes());
    let digest = hasher.finalize();
    let bytes: &[u8] = digest.as_ref();
    hex(bytes)
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

fn api_error(code: u64) -> CoreError {
    let kind = match code {
        4 | 9 | 14 | 15 => ErrorCode::Unauthorized,
        10 | 13 | 26 | 32 | 33 => ErrorCode::PermissionDenied,
        11 | 16 => ErrorCode::Offline,
        29 => ErrorCode::RateLimited { retry_after_ms: None },
        2 | 3 | 5 | 6 | 7 => ErrorCode::InvalidInput,
        _ => ErrorCode::Internal,
    };
    CoreError::new(kind, format!("Last.fm refused the request with error {code}"))
}

//! The only path from the plugin protocol to the network.

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::platform::{Secret, Service};
use au_contracts::provider::{SourceConfig, SourceKind};
use au_contracts::rt::Runtime;
use au_net::http::{Body, Method, Net, Request, Response, Retry};
use serde::Serialize;
use serde::de::DeserializeOwned;
use url::Url;

use crate::limits::{bounded_json, valid_id};

const MAX_BYTES: u64 = 8 * 1024 * 1024;
const TIMEOUT_MS: u32 = 10_000;
pub(crate) const STREAM_MS: u32 = 20_000;

pub(crate) struct Client {
    pub id: SourceId,
    pub rt: Arc<dyn Runtime>,
    pub token: Option<Secret>,
    base: Url,
    net: Arc<Net>,
}

impl Client {
    pub fn new(cfg: SourceConfig, net: Arc<Net>, rt: Arc<dyn Runtime>) -> Result<Self, CoreError> {
        let id = cfg.id;
        let invalid = || CoreError::new(ErrorCode::InvalidInput, "invalid HTTP plugin address").from_source(id);
        let mut base = Url::parse(cfg.base_url.as_deref().unwrap_or_default().trim()).map_err(|_| invalid())?;
        if cfg.kind != SourceKind::HttpPlugin || !valid_url(&base) {
            return Err(invalid());
        }
        base.set_query(None);
        base.set_fragment(None);
        if let (Some(host), Some(pin)) = (
            base.host_str(),
            cfg.options.get("certificateSha256").and_then(|v| v.as_str()),
        ) {
            net.accept_certificate(Service::Source(id), host, pin);
        }
        Ok(Self {
            id,
            base,
            net,
            rt,
            token: None,
        })
    }

    pub fn error(&self, code: ErrorCode, message: &'static str) -> CoreError {
        CoreError::new(code, message).from_source(self.id)
    }

    pub fn corrupt(&self) -> CoreError {
        self.error(ErrorCode::Corrupt, "invalid or excessive data in the plugin reply")
    }

    pub fn check_id(&self, id: &str) -> Result<(), CoreError> {
        if !valid_id(id) {
            return Err(self.error(ErrorCode::InvalidInput, "invalid plugin item id"));
        }
        Ok(())
    }

    pub fn request(&self, method: Method, path: &[&str]) -> Result<Request, CoreError> {
        let mut url = self.base.clone();
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| self.error(ErrorCode::InvalidInput, "the plugin address cannot take a path"))?;
            segments.pop_if_empty();
            for part in path {
                self.check_id(part)?;
                segments.push(part);
            }
        }
        let mut req = Request::new(method, url, Service::Source(self.id));
        req.timeout_ms = TIMEOUT_MS;
        if let Some(token) = &self.token {
            req.headers
                .insert("authorization", format!("Bearer {}", token.expose()));
        }
        Ok(req)
    }

    pub fn body(&self, req: &mut Request, value: &impl Serialize) -> Result<(), CoreError> {
        let bytes = serde_json::to_vec(value)
            .map_err(|_| self.error(ErrorCode::InvalidInput, "cannot encode plugin request"))?;
        req.headers.insert("content-type", "application/json");
        req.body = Body::bytes(bytes);
        Ok(())
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &[&str]) -> Result<T, CoreError> {
        self.json(self.request(Method::Get, path)?).await
    }

    pub async fn json<T: DeserializeOwned>(&self, req: Request) -> Result<T, CoreError> {
        let response = self.send(req).await?;
        self.decode(&response)
    }

    pub fn decode<T: DeserializeOwned>(&self, response: &Response) -> Result<T, CoreError> {
        if !bounded_json(&response.body) {
            return Err(self.corrupt());
        }
        response.json().map_err(|_| self.corrupt())
    }

    pub async fn acknowledge(&self, req: Request) -> Result<(), CoreError> {
        let response = self.send(req).await?;
        if !response.body.is_empty() {
            self.decode::<serde::de::IgnoredAny>(&response)?;
        }
        Ok(())
    }

    pub async fn send(&self, req: Request) -> Result<Response, CoreError> {
        let response = self.exchange(req).await?;
        // Net strips credentials across origins, but only exposes the final address to a source.
        if response.url.origin() != self.base.origin() || !valid_url(&response.url) {
            return Err(self.error(ErrorCode::PermissionDenied, "plugin API redirected outside its origin"));
        }
        Ok(response)
    }

    async fn exchange(&self, mut req: Request) -> Result<Response, CoreError> {
        req.max_bytes = Some(MAX_BYTES);
        req.retry = Retry::NONE;
        // Net times each attempt. Include waiting for a slot and all redirects in the same deadline.
        let deadline = self.rt.sleep_ms(u64::from(req.timeout_ms));
        let response = tokio::select! {
            biased;
            _ = deadline => return Err(self.error(ErrorCode::Timeout, "plugin request timed out")),
            answer = self.net.send(req) => answer,
        }
        .map_err(|error| self.error(error.code, "plugin request failed"))?;
        if !(200..300).contains(&response.status) {
            return Err(self.corrupt());
        }
        Ok(response)
    }

    pub fn media_url(&self, raw: &str) -> Result<Url, CoreError> {
        if raw.len() > 16_384 || raw.chars().any(char::is_control) {
            return Err(self.corrupt());
        }
        let url = Url::parse(raw).map_err(|_| self.corrupt())?;
        self.check_media(&url)?;
        Ok(url)
    }

    fn check_media(&self, url: &Url) -> Result<(), CoreError> {
        if !valid_url(url) || (url.scheme() == "http" && url.host() != self.base.host()) {
            return Err(self.error(
                ErrorCode::PermissionDenied,
                "plugin media requires https or http on the same host as the plugin",
            ));
        }
        Ok(())
    }

    pub async fn cover(&self, key: &str) -> Result<Vec<u8>, CoreError> {
        if key.trim().is_empty() {
            return Err(self.error(ErrorCode::NotFound, "no cover"));
        }
        // Media addresses are supplied by the plugin. Never copy the API token onto one.
        let url = self.media_url(key)?;
        let mut req = Request::get(url, Service::Source(self.id));
        req.timeout_ms = TIMEOUT_MS;
        req.public_only = req.url.host() != self.base.host();
        let response = self.exchange(req).await?;
        self.check_media(&response.url)?;
        let first = response.body.iter().copied().find(|b| !b.is_ascii_whitespace());
        if matches!(first, None | Some(b'<' | b'{')) {
            return Err(self.error(ErrorCode::NotFound, "no cover"));
        }
        Ok(response.body)
    }
}

fn valid_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}

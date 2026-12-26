//! Requests, responses and the small types around them.

use std::fmt;
use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Service;
use url::Url;

use super::url::diagnostic_url;

/// HTTP methods the app uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Head => "HEAD",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }

    /// Whether repeating the method has no extra effect.
    pub fn is_idempotent(&self) -> bool {
        matches!(self, Self::Get | Self::Head | Self::Put | Self::Delete)
    }
}

/// Request and response headers. Names are stored lowercase; values never appear in `Debug`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Headers {
    entries: Vec<(String, String)>,
}

impl Headers {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces every value with this name.
    pub fn insert(&mut self, name: impl AsRef<str>, value: impl Into<String>) {
        let name = name.as_ref().trim().to_ascii_lowercase();
        let value = value.into();
        self.entries.retain(|(existing, _)| existing != &name);
        self.entries.push((name, value));
    }

    /// Adds another value for this name.
    pub fn append(&mut self, name: impl AsRef<str>, value: impl Into<String>) {
        let name = name.as_ref().trim().to_ascii_lowercase();
        self.entries.push((name, value.into()));
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        let wanted = name.trim().to_ascii_lowercase();
        self.entries
            .iter()
            .find(|entry| entry.0.as_str() == wanted.as_str())
            .map(|entry| entry.1.as_str())
    }

    pub fn get_all<'a>(&'a self, name: &str) -> impl Iterator<Item = &'a str> + 'a {
        let wanted = name.trim().to_ascii_lowercase();
        self.entries
            .iter()
            .filter(move |entry| entry.0.as_str() == wanted.as_str())
            .map(|entry| entry.1.as_str())
    }

    pub fn remove(&mut self, name: &str) {
        let wanted = name.trim().to_ascii_lowercase();
        self.entries.retain(|(existing, _)| existing != &wanted);
    }

    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().map(|(name, value)| (name.as_str(), value.as_str()))
    }

    /// Login and error pages can arrive with a successful HTTP status.
    pub fn is_html(&self) -> bool {
        self.get_all("content-type").any(|value| {
            let mime = value.split_once(';').map_or(value, |(mime, _)| mime).trim();
            mime.eq_ignore_ascii_case("text/html") || mime.eq_ignore_ascii_case("application/xhtml+xml")
        })
    }

    /// Parses `Retry-After` when it is a number of seconds, as servers send it for `429` and `503`.
    pub fn retry_after_ms(&self) -> Option<u64> {
        let seconds = self.get("retry-after")?.trim().parse::<u64>().ok()?;
        Some(seconds.saturating_mul(1_000))
    }
}

impl fmt::Debug for Headers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Headers(***)")
    }
}

/// A request body. `Debug` never prints its bytes.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Body(Arc<Vec<u8>>);

impl Body {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn bytes(bytes: impl Into<Vec<u8>>) -> Self {
        Self(Arc::new(bytes.into()))
    }

    pub fn text(text: impl Into<String>) -> Self {
        Self::bytes(text.into().into_bytes())
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_slice()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<Vec<u8>> for Body {
    fn from(bytes: Vec<u8>) -> Self {
        Self::bytes(bytes)
    }
}

impl From<&[u8]> for Body {
    fn from(bytes: &[u8]) -> Self {
        Self::bytes(bytes.to_vec())
    }
}

impl From<String> for Body {
    fn from(text: String) -> Self {
        Self::text(text)
    }
}

impl From<&str> for Body {
    fn from(text: &str) -> Self {
        Self::text(text)
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Body(***)")
    }
}

/// Retry policy of a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retry {
    /// Extra attempts after the first one.
    pub attempts: u8,
    /// The caller promises that repeating the request has no extra effect, even for `POST` and `PATCH`.
    pub idempotent: bool,
}

impl Default for Retry {
    fn default() -> Self {
        Self {
            attempts: 2,
            idempotent: false,
        }
    }
}

impl Retry {
    /// No second attempt, ever.
    pub const NONE: Self = Self {
        attempts: 0,
        idempotent: false,
    };

    pub fn times(attempts: u8) -> Self {
        Self {
            attempts,
            idempotent: false,
        }
    }

    pub fn idempotent(mut self) -> Self {
        self.idempotent = true;
        self
    }
}

/// One request through `Net`. `Debug` hides the query, every header value and the body.
#[derive(Clone)]
pub struct Request {
    pub method: Method,
    pub url: Url,
    pub headers: Headers,
    pub body: Body,
    /// `0` means no timeout; otherwise the whole attempt (`send`) or the wait for the response head (`open`).
    pub timeout_ms: u32,
    pub retry: Retry,
    pub service: Service,
    pub max_bytes: Option<u64>,
    /// Check that the connection goes to a public internet address; skipped in the browser.
    pub public_only: bool,
    /// The caller wants to read what the server says to an error. Then no status is one, and none is tried again.
    pub any_status: bool,
}

impl Request {
    /// A request with a 15 s timeout, the default retry policy and no size limit.
    pub fn new(method: Method, url: Url, service: Service) -> Self {
        Self {
            method,
            url,
            headers: Headers::new(),
            body: Body::empty(),
            timeout_ms: 15_000,
            retry: Retry::default(),
            service,
            max_bytes: None,
            public_only: false,
            any_status: false,
        }
    }

    pub fn get(url: Url, service: Service) -> Self {
        Self::new(Method::Get, url, service)
    }
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("url", &diagnostic_url(&self.url, &self.service))
            .field("headers", &self.headers)
            .field("body", &self.body)
            .field("timeout_ms", &self.timeout_ms)
            .field("retry", &self.retry)
            .field("service", &self.service)
            .field("max_bytes", &self.max_bytes)
            .field("public_only", &self.public_only)
            .field("any_status", &self.any_status)
            .finish()
    }
}

/// A completed response. `Debug` hides the body and any query in `url`.
#[derive(Clone)]
pub struct Response {
    pub status: u16,
    pub url: Url,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Response {
    pub fn text(&self) -> Result<String, CoreError> {
        String::from_utf8(self.body.clone())
            .map_err(|_| CoreError::new(ErrorCode::Corrupt, "the response text is not valid UTF-8"))
    }

    pub fn json<T: serde::de::DeserializeOwned>(&self) -> Result<T, CoreError> {
        serde_json::from_slice(&self.body).map_err(|error| {
            CoreError::new(
                ErrorCode::Corrupt,
                format!(
                    "the response is not valid JSON (line {}, column {})",
                    error.line(),
                    error.column()
                ),
            )
        })
    }
}

impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("headers", &self.headers)
            .field("body_len", &self.body.len())
            .finish()
    }
}

//! A fresh stream descriptor for each playback or refresh. No audio is downloaded here.

use std::collections::{BTreeMap, BTreeSet};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use au_contracts::platform::Private;
use au_contracts::provider::{Header, StreamRequest, StreamSource};
use au_net::http::Method;
use serde::Deserialize;
use serde_json::json;

use crate::HttpPluginProvider;
use crate::catalog::audio_format;
use crate::client::STREAM_MS;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stream {
    url: String,
    headers: Option<BTreeMap<String, String>>,
    codec: Option<String>,
    bitrate_kbps: Option<u32>,
    supports_range: Option<bool>,
    content_length: Option<u64>,
    expires_at: Option<UnixMs>,
}

impl HttpPluginProvider {
    pub(crate) async fn stream_source(&self, item: &str, request: &StreamRequest) -> Result<StreamSource, CoreError> {
        if !self.stream {
            return Err(self.unsupported());
        }
        let mut req = self.client.request(Method::Post, &["stream", item])?;
        self.client.body(
            &mut req,
            &json!({"maxKbps": request.max_kbps, "accept": request.accept}),
        )?;
        let start = self.client.rt.mono_ms();
        for _ in 0..2 {
            let elapsed = self.client.rt.mono_ms().saturating_sub(start);
            if elapsed >= u64::from(STREAM_MS) {
                return Err(self.client.error(ErrorCode::Timeout, "plugin stream request timed out"));
            }
            req.timeout_ms = STREAM_MS - elapsed as u32;
            let stream: Stream = self.client.json(req.clone()).await?;
            let url = self.client.media_url(&stream.url)?;
            if stream
                .expires_at
                .is_some_and(|expires| expires <= self.client.rt.unix_ms())
            {
                continue;
            }
            let headers = self.stream_headers(stream.headers.unwrap_or_default())?;
            return Ok(StreamSource::Http {
                url: Private::new(url.to_string()),
                headers,
                supports_range: stream.supports_range.unwrap_or(false),
                content_length: stream.content_length,
                expires_at: stream.expires_at,
                format: audio_format(stream.codec, stream.bitrate_kbps),
            });
        }
        Err(self
            .client
            .error(ErrorCode::MediaUnplayable, "plugin returned an expired stream twice"))
    }

    fn stream_headers(&self, values: BTreeMap<String, String>) -> Result<Vec<Header>, CoreError> {
        if values.len() > 32 {
            return Err(self.client.corrupt());
        }
        let mut names = BTreeSet::new();
        let mut headers = Vec::new();
        for (name, value) in values {
            let lower = name.to_ascii_lowercase();
            if name.is_empty()
                || name.len() > 128
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
                || value.len() > 8192
                || value.chars().any(char::is_control)
                || forbidden(&lower)
                || !names.insert(lower)
            {
                return Err(self.client.corrupt());
            }
            headers.push(Header {
                name,
                value: Private::new(value),
            });
        }
        Ok(headers)
    }
}

// The plugin can supply a media credential, never framing, routing or browser security headers.
fn forbidden(name: &str) -> bool {
    name.starts_with("proxy-")
        || name.starts_with("sec-")
        || matches!(
            name,
            "host"
                | "content-length"
                | "transfer-encoding"
                | "connection"
                | "keep-alive"
                | "te"
                | "trailer"
                | "upgrade"
                | "origin"
                | "cookie"
                | "cookie2"
                | "range"
                | "expect"
        )
}

//! A response may fill a hole only after its identity and byte offsets have been checked.

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, UnixMs};
use au_contracts::platform::{Private, Service};
use au_contracts::provider::Header;
use au_contracts::rt::Runtime;
use au_net::http::{BodyStream, Headers, Net, Request, Retry};
use futures_util::StreamExt;

pub(super) struct Remote {
    net: Arc<Net>,
    request: Request,
    expires: Option<UnixMs>,
    pub ranges: bool,
    pub len: Option<u64>,
    pub duration_ms: Option<u32>,
    identity: Option<Identity>,
}

#[derive(PartialEq)]
struct Identity {
    etag: Option<String>,
    modified: Option<String>,
}

impl Identity {
    fn validator(&self) -> Option<&str> {
        self.etag
            .as_deref()
            .filter(|s| !s.starts_with("W/"))
            .or(self.modified.as_deref())
    }
}

pub(super) struct Connection {
    body: BodyStream,
    pub at: u64,
    end: Option<u64>,
}

impl Remote {
    pub fn new(
        net: Arc<Net>,
        url: Private,
        headers: Vec<Header>,
        ranges: bool,
        len: Option<u64>,
        expires: Option<UnixMs>,
        source: SourceId,
    ) -> Result<Self, CoreError> {
        let url = url
            .expose()
            .parse()
            .map_err(|_| CoreError::new(ErrorCode::InvalidInput, "invalid audio stream address"))?;
        let mut request = Request::get(url, Service::Source(source));
        for header in headers {
            request.headers.append(header.name, header.value.expose());
        }
        request.headers.remove("range");
        request.headers.remove("if-range");
        #[cfg(not(target_family = "wasm"))]
        request.headers.insert("accept-encoding", "identity");
        Ok(Self {
            net,
            request,
            expires,
            ranges,
            len,
            duration_ms: None,
            identity: None,
        })
    }

    pub fn expired(&self, rt: &dyn Runtime) -> bool {
        self.expires.is_some_and(|t| rt.unix_ms() >= t)
    }

    pub async fn connect(&mut self, at: u64, rt: &dyn Runtime) -> Result<Connection, CoreError> {
        let mut request = self.request.clone();
        request.retry = Retry::NONE;
        let validator = self.identity.as_ref().and_then(Identity::validator);
        if self.ranges {
            request.headers.insert("range", format!("bytes={at}-"));
            if let Some(tag) = validator {
                request.headers.insert("if-range", tag);
            }
        }
        let body = self.net.open(request).await.map_err(|error| {
            let message = if self.expired(rt) {
                "the audio stream address expired"
            } else {
                "the audio stream request failed"
            };
            CoreError::new(error.code, message)
        })?;
        let headers = body.headers();
        if headers.is_html() {
            return Err(CoreError::new(ErrorCode::Corrupt, "the stream returned a web page"));
        }
        let identity = Identity {
            etag: headers.get("etag").map(str::to_owned),
            modified: headers.get("last-modified").map(str::to_owned),
        };
        if self.identity.as_ref().is_some_and(|old| *old != identity) {
            return Err(changed());
        }
        if headers.get_all("etag").count() > 1 || headers.get_all("content-range").count() > 1 {
            return Err(invalid());
        }
        if headers
            .get("content-encoding")
            .is_some_and(|s| !s.eq_ignore_ascii_case("identity"))
        {
            return Err(invalid());
        }

        let (end, len) = match body.status() {
            206 if self.ranges => {
                let (end, total) = partial(&body, at)?;
                if body.content_length().is_some_and(|n| n != end - at) {
                    return Err(invalid());
                }
                (Some(end), total)
            }
            // A full response to If-Range means the server rejected the old validator.
            200 if self.ranges && self.identity.is_some() => return Err(changed()),
            200 if at == 0 && !headers.contains("content-range") => {
                self.ranges = false;
                (body.content_length(), body.content_length())
            }
            _ => return Err(invalid()),
        };
        if let Some(total) = len {
            self.set_len(total)?;
        }
        if end.zip(self.len).is_some_and(|(last, total)| last > total) {
            return Err(changed());
        }
        // A duration on a short range may refer to that fragment. Accept
        // only a response covering a known, finite resource from byte zero.
        if self.identity.is_none() && at == 0 && len.is_some_and(|n| n > 0) && end == len {
            self.duration_ms = duration_ms(headers);
        }
        self.identity = Some(identity);
        Ok(Connection { body, at, end })
    }

    pub fn set_len(&mut self, len: u64) -> Result<(), CoreError> {
        if self.len.is_some_and(|old| old != len) {
            return Err(changed());
        }
        self.len = Some(len);
        Ok(())
    }
}

fn duration_ms(headers: &Headers) -> Option<u32> {
    let mut values = headers
        .get_all("content-duration")
        .chain(headers.get_all("x-content-duration"));
    let seconds = values.next()?.trim();
    if values.next().is_some() || seconds.len() > 32 || !seconds.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        return None;
    }
    let ms = (seconds.parse::<f64>().ok()? * 1_000.0).round();
    (1.0..=f64::from(u32::MAX)).contains(&ms).then_some(ms as u32)
}

impl Connection {
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>, CoreError> {
        let chunk = self
            .body
            .next()
            .await
            .transpose()
            .map_err(|error| CoreError::new(error.code, "the audio stream was interrupted"))?;
        if let Some(bytes) = &chunk {
            let next = self.at.checked_add(bytes.len() as u64).ok_or_else(invalid)?;
            if self.end.is_some_and(|end| next > end) {
                return Err(changed());
            }
            self.at = next;
        } else if self.end.is_some_and(|end| self.at != end) {
            return Err(CoreError::new(ErrorCode::Offline, "the audio stream ended early"));
        }
        Ok(chunk)
    }
}

fn partial(body: &BodyStream, at: u64) -> Result<(u64, Option<u64>), CoreError> {
    // Some cross-origin servers expose Content-Length but hide Content-Range. Our request
    // is open-ended, but the extent of a 206 need not be the resource length.
    #[cfg(target_family = "wasm")]
    if !body.headers().contains("content-range") {
        let end = body
            .content_length()
            .filter(|&n| n > 0)
            .and_then(|n| at.checked_add(n))
            .ok_or_else(invalid)?;
        return Ok((end, None));
    }
    let value = body.headers().get("content-range").ok_or_else(invalid)?;
    let (unit, extent) = value.split_once(' ').ok_or_else(invalid)?;
    let (range, total) = extent.split_once('/').ok_or_else(invalid)?;
    let (start, last) = range.split_once('-').ok_or_else(invalid)?;
    let end = last
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_add(1))
        .ok_or_else(invalid)?;
    if !unit.eq_ignore_ascii_case("bytes") || start.parse::<u64>().ok() != Some(at) || end <= at {
        return Err(invalid());
    }
    let len = if total == "*" {
        None
    } else {
        Some(total.parse().map_err(|_| invalid())?)
    };
    Ok((end, len))
}

pub(super) fn changed() -> CoreError {
    CoreError::new(ErrorCode::Conflict, "the server changed the audio file during playback")
}

fn invalid() -> CoreError {
    CoreError::new(ErrorCode::Corrupt, "invalid audio stream response or byte range")
}

//! Streaming response bodies and the transport boundary.

use std::fmt;
use std::pin::Pin;
use std::task::{Context, Poll};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Service;
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync};
use futures_util::Stream;
use tokio::sync::OwnedSemaphorePermit;
use url::Url;

use super::types::{Body, Headers, Method, Response};
use super::url::redact_url;
#[cfg(target_family = "wasm")]
use super::web::AbortOnDrop;

#[cfg(not(target_family = "wasm"))]
type BoxByteStream = Pin<Box<dyn Stream<Item = Result<Vec<u8>, CoreError>> + Send + 'static>>;
#[cfg(target_family = "wasm")]
type BoxByteStream = Pin<Box<dyn Stream<Item = Result<Vec<u8>, CoreError>> + 'static>>;

/// A response whose body is read in chunks. Dropping it cancels the request and returns its place in the limits.
pub struct BodyStream {
    status: u16,
    url: Url,
    headers: Headers,
    content_length: Option<u64>,
    inner: Option<BoxByteStream>,
    limit: Option<u64>,
    read: u64,
    permit: Option<OwnedSemaphorePermit>,
    #[cfg(target_family = "wasm")]
    abort: Option<AbortOnDrop>,
}

impl BodyStream {
    /// A streamed response, for transports and tests. `Content-Length` supplies the length when present.
    pub fn from_stream<S>(status: u16, url: Url, headers: Headers, stream: S) -> Self
    where
        S: Stream<Item = Result<Vec<u8>, CoreError>> + MaybeSend + 'static,
    {
        let content_length = headers
            .get("content-length")
            .and_then(|value| value.parse::<u64>().ok());
        Self::with_length(status, url, headers, content_length, stream)
    }

    pub fn empty(status: u16, url: Url, headers: Headers) -> Self {
        Self::from_stream(
            status,
            url,
            headers,
            futures_util::stream::empty::<Result<Vec<u8>, CoreError>>(),
        )
    }

    pub(crate) fn with_length<S>(
        status: u16,
        url: Url,
        headers: Headers,
        content_length: Option<u64>,
        stream: S,
    ) -> Self
    where
        S: Stream<Item = Result<Vec<u8>, CoreError>> + MaybeSend + 'static,
    {
        let inner: BoxByteStream = Box::pin(stream);
        Self {
            status,
            url,
            headers,
            content_length,
            inner: Some(inner),
            limit: None,
            read: 0,
            permit: None,
            #[cfg(target_family = "wasm")]
            abort: None,
        }
    }

    pub(crate) fn from_response(response: Response) -> Self {
        let Response {
            status,
            url,
            headers,
            body,
        } = response;
        let content_length = Some(body.len() as u64);
        Self::with_length(
            status,
            url,
            headers,
            content_length,
            futures_util::stream::iter(vec![Ok::<Vec<u8>, CoreError>(body)]),
        )
    }

    pub fn status(&self) -> u16 {
        self.status
    }

    pub fn url(&self) -> &Url {
        &self.url
    }

    pub fn headers(&self) -> &Headers {
        &self.headers
    }

    pub fn content_length(&self) -> Option<u64> {
        self.content_length
    }

    pub(crate) fn set_limit(&mut self, limit: u64) {
        self.limit = Some(limit);
    }

    pub(crate) fn attach_permit(&mut self, permit: OwnedSemaphorePermit) {
        self.permit = Some(permit);
    }

    #[cfg(target_family = "wasm")]
    pub(super) fn set_abort(&mut self, abort: AbortOnDrop) {
        self.abort = Some(abort);
    }

    /// Reads the whole body into memory.
    pub(crate) async fn into_response(mut self) -> Result<Response, CoreError> {
        use futures_util::StreamExt;
        let mut body = Vec::new();
        while let Some(chunk) = self.next().await {
            body.extend_from_slice(&chunk?);
        }
        Ok(Response {
            status: self.status,
            url: self.url.clone(),
            headers: self.headers.clone(),
            body,
        })
    }
}

impl Stream for BodyStream {
    type Item = Result<Vec<u8>, CoreError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            let polled = match this.inner.as_mut() {
                Some(inner) => inner.as_mut().poll_next(cx),
                None => return Poll::Ready(None),
            };
            match polled {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => {
                    this.inner = None;
                    this.permit = None;
                    #[cfg(target_family = "wasm")]
                    {
                        this.abort = None;
                    }
                    return Poll::Ready(None);
                }
                Poll::Ready(Some(Err(error))) => {
                    this.inner = None;
                    this.permit = None;
                    #[cfg(target_family = "wasm")]
                    {
                        this.abort = None;
                    }
                    return Poll::Ready(Some(Err(error)));
                }
                Poll::Ready(Some(Ok(chunk))) => {
                    let total = this.read.saturating_add(chunk.len() as u64);
                    if let Some(limit) = this.limit
                        && total > limit
                    {
                        this.inner = None;
                        this.permit = None;
                        #[cfg(target_family = "wasm")]
                        {
                            this.abort = None;
                        }
                        return Poll::Ready(Some(Err(CoreError::new(
                            ErrorCode::InvalidInput,
                            "the response body exceeds the size limit",
                        ))));
                    }
                    this.read = total;
                    if chunk.is_empty() {
                        continue;
                    }
                    return Poll::Ready(Some(Ok(chunk)));
                }
            }
        }
    }
}

impl fmt::Debug for BodyStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BodyStream")
            .field("status", &self.status)
            .field("url", &redact_url(&self.url))
            .field("headers", &self.headers)
            .field("content_length", &self.content_length)
            .field("read", &self.read)
            .finish()
    }
}

/// One HTTP exchange for a custom transport. `Net` adds retries, redirects and limits above it.
#[derive(Clone)]
pub struct TransportRequest {
    pub method: Method,
    pub url: Url,
    pub headers: Headers,
    pub body: Body,
    pub service: Service,
    pub public_only: bool,
}

impl fmt::Debug for TransportRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TransportRequest")
            .field("method", &self.method)
            .field("url", &redact_url(&self.url))
            .field("headers", &self.headers)
            .field("body", &self.body)
            .field("service", &self.service)
            .field("public_only", &self.public_only)
            .finish()
    }
}

/// The lowest layer: sends one request and returns its response head and body stream. Never follows redirects.
pub trait Transport: MaybeSend + MaybeSync {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>>;
}

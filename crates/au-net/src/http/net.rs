//! The one door to the network.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Service;
use au_contracts::rt::Runtime;
use futures_util::future::{Either, select};
use tokio::sync::OwnedSemaphorePermit;
use url::Url;

use super::address::check_public_url;
use super::certificates::CertificateRules;
use super::error::{is_retryable_status, retry_delay_ms, status_error};
use super::limits::HostLimiter;
use super::redirect::{self, MAX_REDIRECTS, is_redirect};
use super::stream::{BodyStream, Transport, TransportRequest};
use super::types::{Body, Headers, Method, Request, Response};
use super::url::{diagnostic_url, host_key, invalid_input, validate_headers, validate_url};

/// Configuration of the shared client. `NetConfig::default()` uses the real network.
#[derive(Clone, Default)]
pub struct NetConfig {
    /// Fingerprints the user accepted, shared with `Net::certificates()`.
    pub certificates: Arc<CertificateRules>,
    /// Alternate transport, used by tests to drive `Net` without sockets.
    #[doc(hidden)]
    pub transport: Option<Arc<dyn Transport>>,
}

impl NetConfig {
    pub fn new() -> Self {
        Self::default()
    }
}

impl fmt::Debug for NetConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetConfig")
            .field("certificates", &self.certificates)
            .field("transport", &self.transport.is_some())
            .finish()
    }
}

/// One polite, private HTTP client for every service, natively and in the browser.
///
/// Every request names its [`Service`]; `Net` checks the offline switch, limits requests per host, retries only
/// when it is safe, follows redirects itself and hides secrets from logs and errors.
pub struct Net {
    rt: Arc<dyn Runtime>,
    transport: Arc<dyn Transport>,
    certificates: Arc<CertificateRules>,
    offline_only: AtomicBool,
    limiter: HostLimiter,
}

impl Net {
    pub fn new(cfg: NetConfig, rt: Arc<dyn Runtime>) -> Arc<Self> {
        #[cfg(not(target_family = "wasm"))]
        super::native::install_crypto_provider();
        let NetConfig {
            certificates,
            transport,
        } = cfg;
        let transport: Arc<dyn Transport> = match transport {
            Some(transport) => transport,
            None => platform_transport(certificates.clone()),
        };
        Arc::new(Self {
            rt,
            transport,
            certificates,
            offline_only: AtomicBool::new(false),
            limiter: HostLimiter::new(),
        })
    }

    /// Loads the whole body into memory, up to `max_bytes`.
    pub async fn send(&self, req: Request) -> Result<Response, CoreError> {
        self.send_checked(req, |_| true).await
    }

    /// Apply a caller's destination policy before connecting, including on every redirect.
    pub async fn send_checked(
        &self,
        req: Request,
        allowed: impl Fn(&Url) -> bool + Send + Sync,
    ) -> Result<Response, CoreError> {
        self.run(req, Collect::All, &allowed).await?.into_response().await
    }

    /// Check each destination and collect only successful bodies. Error statuses and
    /// headers remain available even if the error page exceeds the asset's byte limit.
    pub async fn send_checked_success(
        &self,
        mut req: Request,
        allowed: impl Fn(&Url) -> bool + Send + Sync,
    ) -> Result<Response, CoreError> {
        req.any_status = true;
        self.run(req, Collect::Success, &allowed).await?.into_response().await
    }

    /// Returns the response head and a streaming body. Dropping the stream cancels the request.
    pub async fn open(&self, req: Request) -> Result<BodyStream, CoreError> {
        match self.run(req, Collect::Stream, &|_| true).await? {
            Final::Stream(stream) => Ok(stream),
            Final::Response(response) => Ok(BodyStream::from_response(response)),
        }
    }

    /// With `on`, only requests for the user's own sources may use the network.
    pub fn set_offline_only(&self, on: bool) {
        self.offline_only.store(on, Ordering::Relaxed);
    }

    fn check_access(&self, service: &Service, url: &url::Url) -> Result<(), CoreError> {
        if self.offline_only.load(Ordering::Relaxed) && !matches!(service, Service::Source(_)) {
            let error = CoreError::new(
                ErrorCode::PermissionDenied,
                "offline only: this service may not use the network",
            );
            tracing::warn!(url = %diagnostic_url(url, service), code = ?error.code, "request refused");
            return Err(error);
        }
        Ok(())
    }

    /// The accepted certificate fingerprints, as configured by source options.
    pub fn certificates(&self) -> Arc<CertificateRules> {
        self.certificates.clone()
    }

    /// Accepts one SHA-256 certificate fingerprint for `service` on `host`, and no other host.
    ///
    /// A source's `certificateSha256` option is registered with `Service::Source(id)` and the host of its address.
    pub fn accept_certificate(&self, service: Service, host: &str, sha256: &str) {
        self.certificates.accept(service, host, sha256);
    }

    /// A TLS configuration with the same certificate rules, for web sockets that do not go through `Net`.
    ///
    /// It advertises HTTP/1.1, which WebSocket upgrades need.
    #[cfg(not(target_family = "wasm"))]
    pub fn tls_config(&self, service: Service) -> Result<rustls::ClientConfig, CoreError> {
        super::native::tls_config(service, self.certificates.clone(), vec![b"http/1.1".to_vec()])
    }

    /// The certificate verifier used for `service`, for transports that build their own rustls config.
    #[cfg(not(target_family = "wasm"))]
    pub fn certificate_verifier(
        &self,
        service: Service,
    ) -> Result<Arc<dyn rustls::client::danger::ServerCertVerifier>, CoreError> {
        super::native::certificate_verifier(service, self.certificates.clone())
    }

    async fn run(
        &self,
        req: Request,
        collect: Collect,
        allowed: &(dyn Fn(&Url) -> bool + Sync),
    ) -> Result<Final, CoreError> {
        let Request {
            mut method,
            mut url,
            mut headers,
            mut body,
            timeout_ms,
            retry,
            service,
            max_bytes,
            public_only,
            any_status,
        } = req;
        let mut redirects: u32 = 0;
        loop {
            if !allowed(&url) {
                return Err(CoreError::new(
                    ErrorCode::PermissionDenied,
                    "destination is not allowed",
                ));
            }
            self.check_access(&service, &url)?;
            validate_url(&url)?;
            if matches!(service, Service::Art) && (!url.username().is_empty() || url.password().is_some()) {
                return Err(invalid_input("an art address may not carry credentials"));
            }
            validate_headers(&headers)?;
            if public_only {
                // Only a literal address, also after every redirect. A name is resolved and checked right before the
                // connection.
                check_public_url(&url)?;
            }
            let host = host_key(&url).ok_or_else(|| invalid_input("the address has no host"))?;
            tracing::debug!(
                method = method.as_str(),
                url = %diagnostic_url(&url, &service),
                service = ?service,
                "request started"
            );
            let mut attempts: u8 = 0;
            let (status, location) = loop {
                let permit = self.limiter.acquire(self.rt.as_ref(), &host, &service).await?;
                // Policy may change during host throttling or retry backoff.
                self.check_access(&service, &url)?;
                let spec = HopSpec {
                    method,
                    url: &url,
                    headers: &headers,
                    body: &body,
                    service: &service,
                    timeout_ms,
                    max_bytes,
                    public_only,
                    any_status,
                };
                match self.attempt(spec, collect, permit).await {
                    Ok(Hop::Final(final_result)) => {
                        let status = match &final_result {
                            Final::Response(response) => response.status,
                            Final::Stream(stream) => stream.status(),
                        };
                        tracing::debug!(
                            method = method.as_str(),
                            url = %diagnostic_url(&url, &service),
                            status,
                            "response received"
                        );
                        return Ok(final_result);
                    }
                    Ok(Hop::Redirect { status, location }) => break (status, location),
                    Err(failure) => {
                        let allowed = attempts < retry.attempts
                            && (retry.idempotent || method.is_idempotent())
                            && failure.retryable;
                        if allowed {
                            let delay = retry_delay_ms(u32::from(attempts), failure.retry_after_ms);
                            tracing::debug!(
                                method = method.as_str(),
                                url = %diagnostic_url(&url, &service),
                                delay_ms = delay,
                                "retrying request"
                            );
                            self.rt.sleep_ms(delay).await;
                            attempts += 1;
                            continue;
                        }
                        tracing::warn!(
                            method = method.as_str(),
                            url = %diagnostic_url(&url, &service),
                            code = ?failure.error.code,
                            "request failed"
                        );
                        return Err(failure.error);
                    }
                }
            };
            if redirects >= MAX_REDIRECTS {
                let error = redirect::too_many();
                tracing::warn!(url = %diagnostic_url(&url, &service), code = ?error.code, "too many redirects");
                return Err(error);
            }
            let Some(location) = location else {
                let error = redirect::missing_location();
                tracing::warn!(
                    url = %diagnostic_url(&url, &service),
                    code = ?error.code,
                    "redirect without a location"
                );
                return Err(error);
            };
            let next = redirect::follow(&url, status, &location, method, &service)?;
            if next.strip_sensitive {
                // Login payloads can contain a password even without an Authorization header.
                if !next.drop_body && !body.is_empty() {
                    return Err(CoreError::new(
                        ErrorCode::PermissionDenied,
                        "cannot forward a request body to another origin",
                    ));
                }
                redirect::strip_sensitive(&mut headers);
                if matches!(service, Service::Art) {
                    // The account name is only for the origin the user chose.
                    headers.insert("user-agent", concat!("Aurestia/", env!("CARGO_PKG_VERSION")));
                    headers.remove("if-none-match");
                }
            }
            if next.drop_body {
                body = Body::empty();
                headers.remove("content-type");
                headers.remove("content-length");
                headers.remove("content-encoding");
            }
            method = next.method;
            url = next.url;
            redirects += 1;
        }
    }

    async fn attempt(
        &self,
        hop: HopSpec<'_>,
        collect: Collect,
        permit: OwnedSemaphorePermit,
    ) -> Result<Hop, AttemptFailure> {
        let request = TransportRequest {
            method: hop.method,
            url: hop.url.clone(),
            headers: hop.headers.clone(),
            body: hop.body.clone(),
            service: hop.service.clone(),
            public_only: hop.public_only,
        };
        let max_bytes = hop.max_bytes;
        let timeout_ms = hop.timeout_ms;
        let any_status = hop.any_status;
        let transport = self.transport.clone();
        let work = async move {
            let stream = match transport.execute(request).await {
                Ok(stream) => stream,
                Err(error) => return Err(AttemptFailure::from_transport(error)),
            };
            let status = stream.status();
            if is_redirect(status) {
                let location = stream.headers().get("location").map(str::to_owned);
                return Ok(Hop::Redirect { status, location });
            }
            let retry_after_ms = stream.headers().retry_after_ms();
            if !any_status && let Some(error) = status_error(status, retry_after_ms) {
                return Err(AttemptFailure {
                    error,
                    retryable: is_retryable_status(status),
                    retry_after_ms,
                });
            }
            if matches!(collect, Collect::Success) && !(200..300).contains(&status) {
                return Ok(Hop::Final(Final::Response(Response {
                    status,
                    url: stream.url().clone(),
                    headers: stream.headers().clone(),
                    body: Vec::new(),
                })));
            }
            if let Some(limit) = max_bytes
                && let Some(length) = stream.content_length()
                && length > limit
            {
                return Err(AttemptFailure::fatal(too_large()));
            }
            let mut stream = stream;
            if let Some(limit) = max_bytes {
                stream.set_limit(limit);
            }
            if !matches!(collect, Collect::Stream) {
                let response = stream.into_response().await.map_err(AttemptFailure::fatal)?;
                return Ok(Hop::Final(Final::Response(response)));
            }
            stream.attach_permit(permit);
            Ok(Hop::Final(Final::Stream(stream)))
        };
        match timeout_ms {
            0 => work.await,
            ms => {
                let sleep = self.rt.sleep_ms(u64::from(ms));
                match select(Box::pin(work), sleep).await {
                    Either::Left((result, _)) => result,
                    Either::Right(_) => Err(AttemptFailure::timeout(hop.url, hop.service, ms)),
                }
            }
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn platform_transport(certificates: Arc<CertificateRules>) -> Arc<dyn Transport> {
    Arc::new(super::native::NativeTransport::new(certificates))
}

#[cfg(target_family = "wasm")]
fn platform_transport(_certificates: Arc<CertificateRules>) -> Arc<dyn Transport> {
    Arc::new(super::web::WebTransport)
}

#[derive(Clone, Copy)]
struct HopSpec<'a> {
    method: Method,
    url: &'a Url,
    headers: &'a Headers,
    body: &'a Body,
    service: &'a Service,
    timeout_ms: u32,
    max_bytes: Option<u64>,
    public_only: bool,
    any_status: bool,
}

#[derive(Clone, Copy)]
enum Collect {
    Stream,
    All,
    Success,
}

impl Final {
    async fn into_response(self) -> Result<Response, CoreError> {
        match self {
            Self::Response(response) => Ok(response),
            Self::Stream(stream) => stream.into_response().await,
        }
    }
}

enum Final {
    Response(Response),
    Stream(BodyStream),
}

enum Hop {
    Final(Final),
    Redirect { status: u16, location: Option<String> },
}

struct AttemptFailure {
    error: CoreError,
    retryable: bool,
    retry_after_ms: Option<u64>,
}

impl AttemptFailure {
    fn timeout(url: &Url, service: &Service, timeout_ms: u32) -> Self {
        Self {
            error: CoreError::new(
                ErrorCode::Timeout,
                format!(
                    "request timed out after {timeout_ms} ms for {}",
                    diagnostic_url(url, service)
                ),
            ),
            retryable: true,
            retry_after_ms: None,
        }
    }

    fn from_transport(error: CoreError) -> Self {
        let retryable = matches!(&error.code, ErrorCode::Timeout);
        Self {
            error,
            retryable,
            retry_after_ms: None,
        }
    }

    fn fatal(error: CoreError) -> Self {
        Self {
            error,
            retryable: false,
            retry_after_ms: None,
        }
    }
}

fn too_large() -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, "the response body exceeds the size limit")
}

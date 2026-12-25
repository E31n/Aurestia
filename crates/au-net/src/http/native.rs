//! The native transport: reqwest over rustls with the system certificate store.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Service;
use au_contracts::rt::BoxFut;
use futures_util::StreamExt;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, Error as TlsError, OtherError, SignatureScheme};
use sha2::{Digest, Sha256};
use url::Url;

use super::address::public_addresses;
use super::certificates::CertificateRules;
use super::stream::{BodyStream, Transport, TransportRequest};
use super::types::{Headers, Method};
use super::url::diagnostic_url;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

static PROVIDER: Once = Once::new();

/// Installs `ring` as rustls's crypto provider once per program.
///
/// With two providers compiled in, rustls refuses to choose one and panics when a client is built without a
/// provider. `Net::new` calls this before anything can make a client; programs may also call it first thing.
pub fn install_crypto_provider() {
    PROVIDER.call_once(|| {
        // Another crate may already have installed a provider; that one is then kept.
        let _ = ring_provider().install_default();
    });
}

#[expect(
    deprecated,
    reason = "rustls prefers providers with post-quantum algorithms; ring needs no C toolchain on any system we build for"
)]
fn ring_provider() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
}

pub(super) struct NativeTransport {
    certificates: Arc<CertificateRules>,
    clients: Mutex<BTreeMap<(Service, bool), Arc<reqwest::Client>>>,
}

impl NativeTransport {
    pub(super) fn new(certificates: Arc<CertificateRules>) -> Self {
        Self {
            certificates,
            clients: Mutex::new(BTreeMap::new()),
        }
    }

    fn client(&self, service: &Service, public_only: bool) -> Result<Arc<reqwest::Client>, CoreError> {
        let key = (service.clone(), public_only);
        if let Some(client) = lock(&self.clients).get(&key).cloned() {
            return Ok(client);
        }
        let tls = tls_config(
            service.clone(),
            self.certificates.clone(),
            vec![b"h2".to_vec(), b"http/1.1".to_vec()],
        )?;
        let mut builder = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .user_agent(format!("Aurestia/{}", env!("CARGO_PKG_VERSION")));
        if public_only {
            builder = builder.dns_resolver(PublicResolver);
        }
        let client = builder
            .build()
            .map_err(|_| CoreError::new(ErrorCode::Internal, "cannot build the HTTP client"))?;
        let client = Arc::new(client);
        let mut clients = lock(&self.clients);
        Ok(clients.entry(key).or_insert(client).clone())
    }
}

impl Transport for NativeTransport {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        Box::pin(async move {
            let client = self.client(&request.service, request.public_only)?;
            let method = reqwest_method(request.method);
            let mut request_headers = HeaderMap::new();
            for (name, value) in request.headers.iter() {
                let header_name = HeaderName::from_bytes(name.as_bytes())
                    .map_err(|_| CoreError::new(ErrorCode::InvalidInput, "a request header has an invalid name"))?;
                let header_value = HeaderValue::from_str(value)
                    .map_err(|_| CoreError::new(ErrorCode::InvalidInput, "a request header has an invalid value"))?;
                request_headers.append(header_name, header_value);
            }
            let mut builder = client.request(method, request.url.clone()).headers(request_headers);
            if !request.body.is_empty() {
                builder = builder.body(request.body.as_bytes().to_vec());
            }
            let response = builder
                .send()
                .await
                .map_err(|error| map_reqwest_error(&error, &request.url, &request.service))?;
            let status = response.status().as_u16();
            let response_url = response.url().clone();
            let content_length = response.content_length();
            let mut response_headers = Headers::new();
            for (name, value) in response.headers() {
                let text = String::from_utf8_lossy(value.as_bytes()).into_owned();
                response_headers.append(name.as_str(), text);
            }
            let error_url = response_url.clone();
            let stream = response.bytes_stream().map(move |item| {
                item.map(|bytes| bytes.to_vec())
                    .map_err(|error| map_reqwest_error(&error, &error_url, &request.service))
            });
            Ok(BodyStream::with_length(
                status,
                response_url,
                response_headers,
                content_length,
                stream,
            ))
        })
    }
}

pub(super) fn tls_config(
    service: Service,
    rules: Arc<CertificateRules>,
    alpn: Vec<Vec<u8>>,
) -> Result<rustls::ClientConfig, CoreError> {
    install_crypto_provider();
    let provider = provider();
    let verifier = certificate_verifier_with(service, rules, provider.clone())?;
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| tls_setup_error())?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    config.alpn_protocols = alpn;
    Ok(config)
}

pub(super) fn certificate_verifier(
    service: Service,
    rules: Arc<CertificateRules>,
) -> Result<Arc<dyn ServerCertVerifier>, CoreError> {
    install_crypto_provider();
    certificate_verifier_with(service, rules, provider())
}

fn certificate_verifier_with(
    service: Service,
    rules: Arc<CertificateRules>,
    provider: Arc<CryptoProvider>,
) -> Result<Arc<dyn ServerCertVerifier>, CoreError> {
    let platform = rustls_platform_verifier::Verifier::new(provider)
        .map_err(|_| CoreError::new(ErrorCode::Internal, "cannot initialize the system certificate verifier"))?;
    let verifier: Arc<dyn ServerCertVerifier> = Arc::new(TrustedVerifier {
        service,
        rules,
        inner: Arc::new(platform),
    });
    Ok(verifier)
}

fn provider() -> Arc<CryptoProvider> {
    CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(ring_provider()))
}

fn tls_setup_error() -> CoreError {
    CoreError::new(ErrorCode::Internal, "cannot configure TLS")
}

struct TrustedVerifier {
    service: Service,
    rules: Arc<CertificateRules>,
    inner: Arc<dyn ServerCertVerifier>,
}

impl fmt::Debug for TrustedVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TrustedVerifier")
            .field("service", &self.service)
            .finish()
    }
}

impl ServerCertVerifier for TrustedVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        match self
            .inner
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
        {
            Ok(verified) => Ok(verified),
            Err(_) => {
                let fingerprint = sha256_hex(end_entity.as_ref());
                let host = server_name.to_str();
                if self.rules.accepts(&self.service, host.as_ref(), &fingerprint) {
                    Ok(ServerCertVerified::assertion())
                } else {
                    Err(TlsError::InvalidCertificate(CertificateError::Other(OtherError(
                        Arc::new(CertificateFailure { fingerprint }),
                    ))))
                }
            }
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

#[derive(Debug)]
struct CertificateFailure {
    fingerprint: String,
}

impl fmt::Display for CertificateFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "certificate is not trusted (sha256 {})", self.fingerprint)
    }
}

impl std::error::Error for CertificateFailure {}

fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let bytes: &[u8] = digest.as_ref();
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    out
}

/// Resolves a name once, refuses the whole answer if any address is not public, and returns exactly the checked
/// addresses. The connector connects to these addresses; it never looks the name up again.
#[derive(Clone, Copy)]
struct PublicResolver;

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let resolved = tokio::net::lookup_host((host.as_str(), 80))
                .await
                .map_err(|_| {
                    boxed_error(CoreError::new(
                        ErrorCode::Offline,
                        "the host name could not be resolved",
                    ))
                })?
                .map(|mut address| {
                    // Zero lets the connector substitute the port of the scheme (80 or 443).
                    address.set_port(0);
                    address
                });
            let checked = public_addresses(resolved).map_err(boxed_error)?;
            let addrs: Addrs = Box::new(checked.into_iter());
            Ok(addrs)
        })
    }
}

fn boxed_error(error: CoreError) -> BoxError {
    Box::new(error)
}

fn reqwest_method(method: Method) -> reqwest::Method {
    match method {
        Method::Get => reqwest::Method::GET,
        Method::Head => reqwest::Method::HEAD,
        Method::Post => reqwest::Method::POST,
        Method::Put => reqwest::Method::PUT,
        Method::Patch => reqwest::Method::PATCH,
        Method::Delete => reqwest::Method::DELETE,
    }
}

fn map_reqwest_error(error: &reqwest::Error, url: &Url, service: &Service) -> CoreError {
    let safe = diagnostic_url(url, service);
    if let Some(sha256) = find_certificate_sha(error) {
        return CoreError::new(
            ErrorCode::Certificate { sha256 },
            format!("the certificate is not trusted for {safe}"),
        );
    }
    if let Some(found) = find_core_error(error) {
        return found;
    }
    if error.is_timeout() {
        return CoreError::new(ErrorCode::Timeout, format!("the request timed out for {safe}"));
    }
    if error.is_builder() {
        return CoreError::new(ErrorCode::InvalidInput, format!("the request is invalid for {safe}"));
    }
    if error.is_redirect() {
        return CoreError::new(ErrorCode::InvalidInput, format!("the redirect failed for {safe}"));
    }
    if error.is_connect() || error.is_dns() || error.is_request() || error.is_body() || error.is_decode() {
        return CoreError::new(ErrorCode::Offline, format!("cannot reach {safe}"));
    }
    CoreError::new(ErrorCode::Internal, format!("the request failed for {safe}"))
}

fn find_certificate_sha(error: &(dyn std::error::Error + 'static)) -> Option<String> {
    if let Some(tls) = error.downcast_ref::<TlsError>()
        && let TlsError::InvalidCertificate(CertificateError::Other(other)) = tls
        && let Some(failure) = other.0.downcast_ref::<CertificateFailure>()
    {
        return Some(failure.fingerprint.clone());
    }
    if let Some(io) = error.downcast_ref::<std::io::Error>()
        && let Some(inner) = io.get_ref()
    {
        let inner: &(dyn std::error::Error + 'static) = inner;
        if let Some(found) = find_certificate_sha(inner) {
            return Some(found);
        }
    }
    error.source().and_then(find_certificate_sha)
}

fn find_core_error(error: &(dyn std::error::Error + 'static)) -> Option<CoreError> {
    if let Some(core) = error.downcast_ref::<CoreError>() {
        return Some(core.clone());
    }
    if let Some(io) = error.downcast_ref::<std::io::Error>()
        && let Some(inner) = io.get_ref()
    {
        let inner: &(dyn std::error::Error + 'static) = inner;
        if let Some(found) = find_core_error(inner) {
            return Some(found);
        }
    }
    error.source().and_then(find_core_error)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

//! The one door to the network: requests, retries, limits, redirects and certificate rules.
//!
//! `Net` is the only API other crates use for HTTP. It works through `reqwest` with rustls natively and through
//! `fetch` in the browser; the transport is swappable for tests through [`NetConfig::transport`].

mod address;
mod certificates;
mod error;
mod limits;
mod net;
mod redirect;
mod stream;
mod types;
mod url;

#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(target_family = "wasm")]
mod web;

pub use self::address::{check_public_url, is_public_ip, public_addresses};
pub use self::certificates::CertificateRules;
pub use self::error::{retry_delay_ms, status_error};
pub use self::net::{Net, NetConfig};
pub use self::stream::{BodyStream, Transport, TransportRequest};
pub use self::types::{Body, Headers, Method, Request, Response, Retry};
pub use self::url::redact_url;

#[cfg(not(target_family = "wasm"))]
pub use self::native::install_crypto_provider;

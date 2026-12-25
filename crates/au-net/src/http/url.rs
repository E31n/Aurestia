//! URLs in logs and errors, and the few decisions about them shared by all platforms.

#[cfg(not(target_family = "wasm"))]
use std::net::IpAddr;

use au_contracts::error::{CoreError, ErrorCode};
use url::Url;

/// A URL as it may appear in a log line or an error: no credentials, query or fragment.
///
/// Query strings often carry tokens. Everything user-visible uses this instead of the URL itself.
pub fn redact_url(url: &Url) -> String {
    let mut safe = url.clone();
    safe.set_query(None);
    safe.set_fragment(None);
    let _ = safe.set_password(None);
    let _ = safe.set_username("");
    safe.to_string()
}

pub(super) fn diagnostic_url(url: &Url, service: &au_contracts::platform::Service) -> String {
    if matches!(service, au_contracts::platform::Service::Art) {
        return "***".into();
    }
    redact_url(url)
}

/// The host key used for limits and certificate rules: lowercase, without brackets or a trailing dot.
pub(super) fn host_key(url: &Url) -> Option<String> {
    match url.host()? {
        url::Host::Domain(domain) => Some(domain.trim_end_matches('.').to_ascii_lowercase()),
        url::Host::Ipv4(ip) => Some(ip.to_string()),
        url::Host::Ipv6(ip) => Some(ip.to_string()),
    }
}

/// The IP address the URL names directly, if it is a literal rather than a name.
#[cfg(not(target_family = "wasm"))]
pub(super) fn literal_ip(url: &Url) -> Option<IpAddr> {
    match url.host()? {
        url::Host::Ipv4(ip) => Some(IpAddr::V4(ip)),
        url::Host::Ipv6(ip) => Some(IpAddr::V6(ip)),
        url::Host::Domain(_) => None,
    }
}

pub(super) fn validate_url(url: &Url) -> Result<(), CoreError> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid_input("only http and https addresses are allowed"));
    }
    if url.host().is_none() {
        return Err(invalid_input("the address has no host"));
    }
    Ok(())
}

pub(super) fn validate_headers(headers: &super::types::Headers) -> Result<(), CoreError> {
    for (name, value) in headers.iter() {
        if !valid_header_name(name) {
            return Err(invalid_input("a request header has an invalid name"));
        }
        if !valid_header_value(value) {
            return Err(invalid_input("a request header has an invalid value"));
        }
    }
    Ok(())
}

fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

fn valid_header_value(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| byte == b'\t' || (byte >= 0x20 && byte != 0x7f))
}

pub(super) fn invalid_input(message: &str) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}

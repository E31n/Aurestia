//! Redirect decisions.
//!
//! Redirects are followed by `Net` one step at a time so every hop passes the same checks as the first request.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Service;
use url::Url;

use super::types::{Headers, Method};
use super::url::{host_key, invalid_input};

pub(super) const MAX_REDIRECTS: u32 = 5;

pub(super) fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

pub(super) struct Follow {
    pub url: Url,
    pub strip_sensitive: bool,
    pub method: Method,
    pub drop_body: bool,
}

pub(super) fn follow(
    current: &Url,
    status: u16,
    location: &str,
    method: Method,
    service: &Service,
) -> Result<Follow, CoreError> {
    let location = location.trim();
    if location.is_empty() {
        return Err(missing_location());
    }
    let url = current
        .join(location)
        .map_err(|_| invalid_input("the redirect location is not a valid address"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
        return Err(invalid_input("the redirect goes to an unsupported address"));
    }
    if current.scheme() == "https" && url.scheme() != "https" {
        return Err(CoreError::new(
            ErrorCode::PermissionDenied,
            "a redirect from https to http is not allowed",
        ));
    }
    if matches!(service, Service::Widget(_)) && host_key(&url) != host_key(current) {
        return Err(CoreError::new(
            ErrorCode::PermissionDenied,
            "a widget may not be redirected to another host",
        ));
    }
    let strip_sensitive = !same_origin(current, &url);
    let (method, drop_body) = redirect_method(status, method);
    Ok(Follow {
        url,
        strip_sensitive,
        method,
        drop_body,
    })
}

pub(super) fn too_many() -> CoreError {
    invalid_input("too many redirects")
}

pub(super) fn missing_location() -> CoreError {
    invalid_input("the redirect has no location")
}

/// Removes credentials that must never be sent to a different origin.
pub(super) fn strip_sensitive(headers: &mut Headers) {
    headers.remove("authorization");
    headers.remove("cookie");
    headers.remove("cookie2");
    headers.remove("proxy-authorization");
}

fn same_origin(first: &Url, second: &Url) -> bool {
    first.scheme() == second.scheme()
        && first
            .host_str()
            .map(|host| host.to_ascii_lowercase())
            == second.host_str().map(|host| host.to_ascii_lowercase())
        && first.port_or_known_default() == second.port_or_known_default()
}

fn redirect_method(status: u16, method: Method) -> (Method, bool) {
    match status {
        301 | 302 if method == Method::Post => (Method::Get, true),
        303 => (
            if method == Method::Head {
                Method::Head
            } else {
                Method::Get
            },
            true,
        ),
        _ => (method, false),
    }
}

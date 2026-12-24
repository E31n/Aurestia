//! Public-internet checks used by `public_only`.
//!
//! A `public_only` request must never reach the machine or the home network. The name is resolved once, every
//! address is checked, and only those checked addresses are handed to the connector.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use au_contracts::error::{CoreError, ErrorCode};
use url::Url;

#[cfg(not(target_family = "wasm"))]
use super::url::literal_ip;

/// Whether `ip` is an address on the public internet.
///
/// Refuses loopback, private, link-local, unique-local, multicast, unspecified, carrier-grade NAT
/// (`100.64.0.0/10`) and IPv4 addresses embedded in IPv6 (`::ffff:a.b.c.d`, `::a.b.c.d`, NAT64).
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => is_public_v6(address),
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let [first, second, _, _] = address.octets();
    if first == 0 || first == 10 || first == 127 || first >= 224 {
        return false;
    }
    if first == 100 && (second & 0xc0) == 64 {
        // 100.64.0.0/10, carrier-grade NAT.
        return false;
    }
    if first == 169 && second == 254 {
        return false;
    }
    if first == 172 && (16..=31).contains(&second) {
        return false;
    }
    if first == 192 && second == 168 {
        return false;
    }
    true
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    if address.is_unspecified() || address.is_loopback() || address.is_multicast() {
        return false;
    }
    if let Some(mapped) = address.to_ipv4_mapped() {
        return is_public_v4(mapped);
    }
    let segments = address.segments();
    // IPv4-compatible (deprecated) ::a.b.c.d and NAT64 64:ff9b::/96 carry an IPv4 address inside IPv6.
    if let [0, 0, 0, 0, 0, 0, high, low] = segments {
        return is_public_v4(embedded_v4(high, low));
    }
    if let [0x64, 0xff9b, 0, 0, 0, 0, high, low] = segments {
        return is_public_v4(embedded_v4(high, low));
    }
    let first = segments[0];
    if (first & 0xfe00) == 0xfc00 {
        // fc00::/7, unique local.
        return false;
    }
    if (first & 0xffc0) == 0xfe80 || (first & 0xffc0) == 0xfec0 {
        // fe80::/10 link-local and deprecated fec0::/10 site-local.
        return false;
    }
    true
}

fn embedded_v4(high: u16, low: u16) -> Ipv4Addr {
    Ipv4Addr::new(
        (high >> 8) as u8,
        high as u8,
        (low >> 8) as u8,
        low as u8,
    )
}

/// Checks every resolved address and returns exactly those addresses, in the same order.
///
/// If any address is not public, the whole resolution is refused: there is no private fallback.
pub fn public_addresses(
    addresses: impl IntoIterator<Item = SocketAddr>,
) -> Result<Vec<SocketAddr>, CoreError> {
    let addresses: Vec<SocketAddr> = addresses.into_iter().collect();
    if addresses.is_empty() {
        return Err(CoreError::new(
            ErrorCode::Offline,
            "the host name has no addresses",
        ));
    }
    if addresses.iter().any(|address| !is_public_ip(address.ip())) {
        return Err(CoreError::new(
            ErrorCode::PermissionDenied,
            "the host name resolves to an address outside the public internet",
        ));
    }
    Ok(addresses)
}

/// Checks the literal address of a URL for `public_only`.
///
/// A name is checked later by the public-only resolver, right before the connection. In the browser, fetch does
/// not expose the addresses, so this is skipped with a log line saying so.
pub fn check_public_url(url: &Url) -> Result<(), CoreError> {
    platform_check_public_url(url)
}

#[cfg(target_family = "wasm")]
fn platform_check_public_url(url: &Url) -> Result<(), CoreError> {
    tracing::debug!(
        url = %super::url::redact_url(url),
        "public_only is skipped in the browser: fetch hides addresses"
    );
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
fn platform_check_public_url(url: &Url) -> Result<(), CoreError> {
    match literal_ip(url) {
        Some(ip) if !is_public_ip(ip) => Err(blocked()),
        Some(_) => Ok(()),
        None if url.host().is_some() => Ok(()),
        None => Err(CoreError::new(
            ErrorCode::InvalidInput,
            "the address has no host",
        )),
    }
}

#[cfg(not(target_family = "wasm"))]
fn blocked() -> CoreError {
    CoreError::new(
        ErrorCode::PermissionDenied,
        "the address is not on the public internet",
    )
}

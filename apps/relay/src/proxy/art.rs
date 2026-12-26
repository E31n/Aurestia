//! Resolve and pin each hop independently. Nothing from the browser becomes an upstream header.

use std::{
    collections::{HashMap, VecDeque},
    io::Cursor,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    body::{Body, Bytes},
    extract::{ConnectInfo, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use image::{ImageFormat, ImageReader};
use serde::Deserialize;
use tokio::{
    net::lookup_host,
    sync::{OwnedSemaphorePermit, Semaphore},
    time::{Instant, sleep_until, timeout},
};
use url::Url;

use crate::Config;

const MAX_BYTES: usize = 32 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(15);
const MINUTE: Duration = Duration::from_secs(60);
const AGENT: &str = concat!("Aurestia/", env!("CARGO_PKG_VERSION"));

pub(super) struct Art {
    hosts: HashMap<String, tokio::sync::Mutex<Instant>>,
    clients: Mutex<HashMap<IpAddr, VecDeque<Instant>>>,
    slots: Arc<Semaphore>,
    zerochan_user: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct Link {
    url: String,
}

pub(super) async fn get_art(
    State(art): State<Arc<Art>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(link): Query<Link>,
) -> Result<Response, StatusCode> {
    art.admit(peer.ip().to_canonical())?;
    let url = Url::parse(&link.url).map_err(|_| StatusCode::BAD_REQUEST)?;
    // Avoid recording arbitrary text supplied as an unknown host.
    if !art.allowed(&url) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(super::logged(&url, art.fetch(url.clone(), resolve).await))
}

impl Art {
    pub(super) fn new(config: &Config) -> Self {
        Self {
            hosts: config
                .art_hosts
                .iter()
                .map(|name| (name.clone(), tokio::sync::Mutex::new(Instant::now())))
                .collect(),
            clients: Mutex::default(),
            slots: Arc::new(Semaphore::new(4)),
            zerochan_user: config.zerochan_user.clone(),
        }
    }

    fn admit(&self, ip: IpAddr) -> Result<(), StatusCode> {
        let mut clients = self.clients.lock().map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let now = Instant::now();
        clients.retain(|_, times| times.back().is_some_and(|t| now.duration_since(*t) < MINUTE));
        if clients.len() >= 4096 && !clients.contains_key(&ip) {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        let times = clients.entry(ip).or_default();
        while times.front().is_some_and(|t| now.duration_since(*t) >= MINUTE) {
            times.pop_front();
        }
        if times.len() >= 60 {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        times.push_back(now);
        Ok(())
    }

    fn allowed(&self, url: &Url) -> bool {
        let Some(host) = url.domain() else {
            return false;
        };
        matches!(url.scheme(), "http" | "https")
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && self.hosts.contains_key(host)
            && (host != "cdn.jsdelivr.net" || (url.path().starts_with("/gh/arkpedia/") && super::safe_path(url.path())))
    }

    async fn fetch(
        &self,
        mut url: Url,
        lookup: impl AsyncFn(&str, u16) -> Result<SocketAddr, StatusCode>,
    ) -> Result<Response, StatusCode> {
        let permit = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
        timeout(DEADLINE, async {
            for hop in 0..=5 {
                if !self.allowed(&url) {
                    return Err(StatusCode::FORBIDDEN);
                }
                let host = url.domain().ok_or(StatusCode::FORBIDDEN)?;
                let port = url.port_or_known_default().ok_or(StatusCode::FORBIDDEN)?;
                let address = lookup(host, port).await?;
                let response = self.request(&url, host, address).await?;
                if !response.status().is_redirection() {
                    return image_response(response, permit).await;
                }
                let location = response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .filter(|s| !s.trim().is_empty())
                    .ok_or(StatusCode::BAD_GATEWAY)?;
                let next = url.join(location).map_err(|_| StatusCode::BAD_GATEWAY)?;
                if hop == 5 || next.domain() != Some(host) || (url.scheme() == "https" && next.scheme() != "https") {
                    return Err(StatusCode::FORBIDDEN);
                }
                url = next;
            }
            Err(StatusCode::BAD_GATEWAY)
        })
        .await
        .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
    }

    async fn request(&self, url: &Url, host: &str, address: SocketAddr) -> Result<reqwest::Response, StatusCode> {
        let agent = match &self.zerochan_user {
            Some(user) if url.scheme() == "https" && matches!(host, "www.zerochan.net" | "zerochan.net") => {
                format!("{AGENT} - {user}")
            }
            _ => AGENT.to_owned(),
        };
        // A fresh pool cannot reuse a previous connection after DNS has changed.
        let client = super::client()
            .user_agent(agent)
            .resolve(host, address)
            .build()
            .map_err(|_| StatusCode::BAD_GATEWAY)?;
        let mut next = self.hosts.get(host).ok_or(StatusCode::FORBIDDEN)?.lock().await;
        if *next > Instant::now() {
            sleep_until(*next).await;
        }
        *next = Instant::now() + Duration::from_secs(1);
        drop(next);
        client.get(url.clone()).send().await.map_err(|e| {
            if e.is_timeout() {
                StatusCode::GATEWAY_TIMEOUT
            } else {
                StatusCode::BAD_GATEWAY
            }
        })
    }
}

async fn resolve(host: &str, port: u16) -> Result<SocketAddr, StatusCode> {
    let addresses = lookup_host((host, port)).await.map_err(|_| StatusCode::BAD_GATEWAY)?;
    checked_address(addresses)
}

fn checked_address(addresses: impl IntoIterator<Item = SocketAddr>) -> Result<SocketAddr, StatusCode> {
    let addresses = au_net::http::public_addresses(addresses).map_err(|_| StatusCode::FORBIDDEN)?;
    // Apply a narrower policy than the shared client. Even public IPv4 addresses in IPv6 wrappers
    // are refused, as are transition, documentation, benchmarking and special-use blocks.
    for address in &addresses {
        let excluded = match address.ip() {
            IpAddr::V4(ip) => matches!(
                ip.octets(),
                [192, 0, 0 | 2, _] | [192, 88, 99, _] | [198, 18 | 19, _, _] | [198, 51, 100, _] | [203, 0, 113, _]
            ),
            IpAddr::V6(ip) => {
                let [first, second, ..] = ip.segments();
                !(0x2000..=0x3fff).contains(&first)
                    || first == 0x2002
                    || (first == 0x2001 && (second < 0x200 || second == 0xdb8))
                    || (first == 0x3fff && second < 0x1000)
            }
        };
        if excluded {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    addresses.first().copied().ok_or(StatusCode::BAD_GATEWAY)
}

// Hold the permit until the last response byte is released, including slow downstream reads.
struct Picture {
    data: Vec<u8>,
    _permit: OwnedSemaphorePermit,
}

impl AsRef<[u8]> for Picture {
    fn as_ref(&self) -> &[u8] {
        &self.data
    }
}

async fn image_response(mut upstream: reqwest::Response, permit: OwnedSemaphorePermit) -> Result<Response, StatusCode> {
    if upstream.status() != StatusCode::OK {
        return Err(if upstream.status() == StatusCode::NOT_FOUND {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::BAD_GATEWAY
        });
    }
    if upstream.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let mut data = Vec::new();
    while let Some(chunk) = upstream.chunk().await.map_err(|_| StatusCode::BAD_GATEWAY)? {
        if chunk.len() > MAX_BYTES - data.len() {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        data.extend_from_slice(&chunk);
    }
    let format = image::guess_format(&data).map_err(|_| StatusCode::UNSUPPORTED_MEDIA_TYPE)?;
    let mime = match format {
        ImageFormat::Png => "image/png",
        ImageFormat::Gif => "image/gif",
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::WebP => "image/webp",
        _ => return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE),
    };
    let (w, h) = ImageReader::with_format(Cursor::new(&data), format)
        .into_dimensions()
        .map_err(|_| StatusCode::UNSUPPORTED_MEDIA_TYPE)?;
    if w.max(h) > 8192 {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let body = Body::from(Bytes::from_owner(Picture { data, _permit: permit }));
    Ok(([(header::CONTENT_TYPE, mime)], body).into_response())
}

#[cfg(test)]
#[path = "../../tests/support/art.rs"]
mod tests;

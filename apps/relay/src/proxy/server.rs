//! Stream both ways. Copy only headers that the browser and the music service need.

use std::{collections::HashMap, sync::Arc, time::Duration};

use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, Method, StatusCode},
    response::Response,
};
use reqwest::Client;
use url::Url;

use crate::Config;

const REQUEST_HEADERS: &[&str] = &[
    "accept",
    "authorization",
    "content-type",
    "range",
    "if-range",
    "if-match",
    "if-none-match",
    "if-modified-since",
    "if-unmodified-since",
    "x-emby-authorization",
    "x-emby-token",
    "x-mediabrowser-token",
];
const RESPONSE_HEADERS: &[&str] = &[
    "content-type",
    "content-length",
    "content-encoding",
    "accept-ranges",
    "content-range",
    "last-modified",
    "etag",
    "x-content-duration",
    "retry-after",
];

pub(super) struct Servers {
    client: Client,
    targets: HashMap<String, Url>,
}

impl Servers {
    pub(super) fn new(config: &Config) -> Result<Self, &'static str> {
        let client = super::client()
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|_| "cannot start the music proxy")?;
        Ok(Self {
            client,
            targets: config.servers.clone(),
        })
    }
}

pub(super) async fn forward(State(servers): State<Arc<Servers>>, req: Request) -> Result<Response, StatusCode> {
    // Work with the original encoded path. A URL join could replace the configured authority.
    let rest = req
        .uri()
        .path()
        .strip_prefix("/proxy/server/")
        .ok_or(StatusCode::NOT_FOUND)?;
    let (name, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let base = servers.targets.get(name).ok_or(StatusCode::NOT_FOUND)?;
    if !super::safe_path(path) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut target = base.clone();
    target.set_path(&format!("{}{path}", base.path().trim_end_matches('/')));
    target.set_query(req.uri().query());
    Ok(super::logged(base, send(&servers.client, target, req).await))
}

async fn send(client: &Client, url: Url, req: Request) -> Result<Response, StatusCode> {
    let (parts, body) = req.into_parts();
    let upload = matches!(parts.method, Method::POST | Method::PUT | Method::DELETE);
    let mut upstream = client
        .request(parts.method, url)
        .headers(selected(&parts.headers, REQUEST_HEADERS));
    if upload {
        upstream = upstream.body(reqwest::Body::wrap_stream(body.into_data_stream()));
    }
    let response = upstream.send().await.map_err(|e| {
        if e.is_timeout() {
            StatusCode::GATEWAY_TIMEOUT
        } else {
            StatusCode::BAD_GATEWAY
        }
    })?;
    let status = response.status();
    let headers = selected(response.headers(), RESPONSE_HEADERS);
    let mut downstream = Response::new(Body::from_stream(response.bytes_stream()));
    *downstream.status_mut() = status;
    *downstream.headers_mut() = headers;
    Ok(downstream)
}

fn selected(headers: &HeaderMap, allow: &[&'static str]) -> HeaderMap {
    let mut result = HeaderMap::new();
    for &name in allow {
        if let Some(value) = headers.get(name) {
            result.insert(name, value.clone());
        }
    }
    result
}

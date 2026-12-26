//! Art is untrusted. Only a music server explicitly named by the host may be on a private network.

mod art;
mod server;

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    extract::Request,
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use reqwest::{Client, ClientBuilder};
use url::Url;

use crate::Config;

pub(super) fn routes(config: &Config) -> Result<Router, &'static str> {
    let methods = get(server::forward)
        .post(server::forward)
        .put(server::forward)
        .delete(server::forward);
    let servers = Router::new()
        .route("/proxy/server/{name}", methods.clone())
        .route("/proxy/server/{name}/", methods.clone())
        .route("/proxy/server/{name}/{*path}", methods)
        .with_state(Arc::new(server::Servers::new(config)?));
    Ok(Router::new()
        .route("/proxy/art", get(art::get_art))
        .with_state(Arc::new(art::Art::new(config)))
        .merge(servers)
        .route_layer(middleware::from_fn(same_site)))
}

// A different site must not use a visitor's browser to operate a private music server.
// The reverse proxy still has to authenticate clients that can reach this service.
async fn same_site(req: Request, next: Next) -> Response {
    let h = req.headers();
    if h.get("sec-fetch-site")
        .is_some_and(|v| v != "same-origin" && v != "none")
        || h.get("sec-fetch-dest")
            .is_some_and(|v| !matches!(v.to_str(), Ok("empty" | "image" | "audio" | "video")))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(req).await
}

fn client() -> ClientBuilder {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(10))
        .no_brotli()
        .no_gzip()
        .no_zstd()
        .no_deflate()
}

fn logged(url: &Url, result: Result<Response, StatusCode>) -> Response {
    let response = result.into_response();
    tracing::info!(
        host = url.host_str().unwrap_or_default(),
        status = response.status().as_u16(),
        "proxy"
    );
    response
}

// Reject ambiguous segments before the origin or another proxy has a chance to decode them again.
fn safe_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    !path.contains(['\\', ';'])
        && !path.contains("//")
        && !path.split('/').any(|part| matches!(part, "." | ".."))
        && !["%2e", "%2f", "%5c", "%25", "%00", "%3b"]
            .iter()
            .any(|encoded| lower.contains(*encoded))
}

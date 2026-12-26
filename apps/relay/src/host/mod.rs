//! Only the trusted web bundle is executable. Proxy responses get a separate policy.

use std::{fs, io::ErrorKind, path::PathBuf};

use axum::{
    extract::{Request, State},
    http::{HeaderValue, StatusCode, Uri, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use tower_http::services::ServeDir;

use crate::Config;

pub(crate) fn files(dir: PathBuf) -> ServeDir {
    ServeDir::new(dir)
        .append_index_html_on_directories(false)
        .precompressed_br()
        .precompressed_gzip()
}

pub(crate) fn policy(config: &Config) -> Result<HeaderValue, &'static str> {
    // Trunk emits an inline module to boot the app. Trust its exact build-time text only.
    let index = fs::read_to_string(config.web_dir.join("index.html")).map_err(|_| "cannot read web index.html")?;
    let mut script = String::from("'self' 'wasm-unsafe-eval'");
    for tag in index.split("<script").skip(1) {
        if let Some((_, rest)) = tag.split_once('>')
            && let Some((body, _)) = rest.split_once("</script>")
            && !body.trim().is_empty()
        {
            let digest = STANDARD.encode(Sha256::digest(body.replace("\r\n", "\n").as_bytes()));
            script.push_str(&format!(" 'sha256-{digest}'"));
        }
    }
    let origins = config.origins.iter().map(String::as_str).collect::<Vec<_>>().join(" ");
    let csp = format!(
        "default-src 'self'; base-uri 'self'; object-src 'none'; frame-ancestors 'none'; \
        script-src {script}; worker-src 'self' blob:; style-src 'self' 'unsafe-inline'; \
        connect-src 'self' blob: {origins}; media-src 'self' blob: {origins}; img-src 'self' data: blob: https:"
    );
    HeaderValue::from_str(&csp).map_err(|_| "invalid browser policy")
}

pub(crate) async fn headers(State(policy): State<HeaderValue>, req: Request, next: Next) -> Response {
    let proxy = req.uri().path().starts_with("/proxy/");
    let mut response = next.run(req).await;
    let h = response.headers_mut();
    h.insert("cross-origin-opener-policy", HeaderValue::from_static("same-origin"));
    h.insert(
        "cross-origin-embedder-policy",
        HeaderValue::from_static("credentialless"),
    );
    h.insert("cross-origin-resource-policy", HeaderValue::from_static("same-origin"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        if proxy {
            HeaderValue::from_static("default-src 'none'; sandbox; frame-ancestors 'none'")
        } else {
            policy
        },
    );
    h.entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    response
}

pub(crate) async fn file(State(mut files): State<ServeDir>, mut req: Request) -> Result<Response, StatusCode> {
    let path = req.uri().path();
    if path == "/proxy" || path.starts_with("/proxy/") {
        return Err(StatusCode::NOT_FOUND);
    }
    let name = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_owned();
    // Preserve the original method and negotiation headers on deep links.
    let fallback = if !name.contains('.') && path != "/" {
        let mut index: Request = Request::default();
        *index.method_mut() = req.method().clone();
        *index.headers_mut() = req.headers().clone();
        *index.uri_mut() = Uri::from_static("/index.html");
        Some(index)
    } else {
        None
    };
    if path == "/" {
        *req.uri_mut() = Uri::from_static("/index.html");
    }
    let mut response = serve(&mut files, req).await?;
    if response.status() == StatusCode::NOT_FOUND
        && let Some(index) = fallback
    {
        response = serve(&mut files, index).await?;
    }
    if response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED {
        let h = response.headers_mut();
        let worker = matches!(
            name.as_str(),
            "sw.js" | "service-worker.js" | "service_worker.js" | "sw.mjs"
        );
        if worker {
            h.insert("service-worker-allowed", HeaderValue::from_static("/"));
        }
        if name.ends_with(".webmanifest") || name == "manifest.json" {
            h.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/manifest+json"),
            );
        } else if name.ends_with(".wasm") {
            h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/wasm"));
        }
        let immutable = !worker
            && !name.ends_with(".html")
            && name.rsplit_once('.').is_some_and(|(stem, _)| {
                stem.split(['.', '-', '_'])
                    .any(|part| part.len() >= 8 && part.bytes().all(|b| b.is_ascii_hexdigit()))
            });
        h.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static(if immutable {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            }),
        );
    }
    Ok(response)
}

async fn serve(files: &mut ServeDir, req: Request) -> Result<Response, StatusCode> {
    match files.try_call(req).await {
        Ok(response) => Ok(response.into_response()),
        Err(e)
            if matches!(
                e.kind(),
                ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::PermissionDenied
            ) =>
        {
            Ok(StatusCode::NOT_FOUND.into_response())
        }
        Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

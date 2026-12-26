//! Exercise the production router over real sockets, without using public DNS or the internet.
#![cfg(test)]

use std::{fs, net::SocketAddr, time::Duration};

use aurestia_relay::{Config, router};
use axum::{
    Router,
    body::{Body, Bytes},
    extract::Request,
    http::StatusCode,
    response::IntoResponse,
};
use reqwest::{Client, Response};
use serde_json::json;
use tokio::net::TcpListener;

async fn serve(app: Router) -> String {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = socket.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(socket, app.into_make_service_with_connect_info::<SocketAddr>())
            .await
            .unwrap();
    });
    format!("http://{addr}")
}

struct Host {
    url: String,
    client: Client,
    dir: tempfile::TempDir,
}

impl Host {
    async fn new(args: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for (name, body) in [
            ("index.html", "the app"),
            ("sw.js", "worker"),
            ("app-3f75c0ab.js", "script"),
            ("manifest.webmanifest", "{}"),
            ("app.wasm", "plain"),
            ("app.wasm.br", "brotli"),
            ("app.wasm.gz", "gzip"),
        ] {
            fs::write(dir.path().join(name), body).unwrap();
        }
        let args = ["--web-dir", dir.path().to_str().unwrap()]
            .into_iter()
            .chain(args.iter().copied());
        let config = Config::parse(args.map(String::from), |_| None).unwrap();
        let url = serve(router(config).unwrap()).await;
        let client = Client::builder()
            .no_proxy()
            .no_brotli()
            .no_gzip()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        Self { url, client, dir }
    }

    async fn get(&self, path: &str) -> Response {
        self.client.get(format!("{}{path}", self.url)).send().await.unwrap()
    }
}

#[tokio::test]
async fn isolation_headers_on_every_page() {
    let relay = Host::new(&[]).await;
    for path in [
        "/",
        "/index.html",
        "/album/3",
        "/sw.js",
        "/app.wasm",
        "/missing.js",
        "/health",
        "/aurestia.json",
    ] {
        let response = relay.get(path).await;
        let h = response.headers();
        assert_eq!(h["cross-origin-opener-policy"], "same-origin");
        assert_eq!(h["cross-origin-embedder-policy"], "credentialless");
        assert_eq!(h["x-content-type-options"], "nosniff");
        assert!(
            h["content-security-policy"]
                .to_str()
                .unwrap()
                .contains("'wasm-unsafe-eval'")
        );
        assert!(!h["cache-control"].to_str().unwrap().contains("immutable"));
        match path {
            "/" | "/index.html" | "/album/3" => {
                assert_eq!(h["cache-control"], "no-cache");
                assert_eq!(response.text().await.unwrap(), "the app");
            }
            "/sw.js" => {
                assert_eq!(h["cache-control"], "no-cache");
                assert_eq!(h["service-worker-allowed"], "/");
            }
            "/app.wasm" => assert_eq!(h["content-type"], "application/wasm"),
            "/missing.js" => assert_eq!(response.status(), 404),
            "/health" => assert_eq!(response.status(), 200),
            _ => assert_eq!(
                response.json::<serde_json::Value>().await.unwrap(),
                json!({"localFiles": false})
            ),
        }
    }
    assert_eq!(
        relay.get("/manifest.webmanifest").await.headers()["content-type"],
        "application/manifest+json"
    );
    assert_eq!(
        relay.get("/app-3f75c0ab.js").await.headers()["cache-control"],
        "public, max-age=31536000, immutable"
    );
    for (coding, data) in [("br", "brotli"), ("gzip", "gzip"), ("br;q=0, gzip", "gzip")] {
        let res = relay
            .client
            .get(format!("{}/app.wasm", relay.url))
            .header("accept-encoding", coding)
            .send()
            .await
            .unwrap();
        assert_eq!(res.headers()["content-type"], "application/wasm");
        assert_eq!(
            res.headers()["content-encoding"],
            if data == "gzip" { "gzip" } else { "br" }
        );
        assert_eq!(res.text().await.unwrap(), data);
    }
}

#[tokio::test]
async fn settings_are_public_but_server_credentials_are_never_configuration() {
    let relay = Host::new(&["--server", "music=https://music.test/base", "--local-files"]).await;
    let settings = relay.get("/aurestia.json").await;
    assert!(
        settings.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("https://music.test")
    );
    assert_eq!(
        settings.json::<serde_json::Value>().await.unwrap(),
        json!({"localFiles":true,"server":"/proxy/server/music"})
    );
    for value in [
        "music=https://user:secret@music.test",
        "music=https://music.test/?key=value",
        "name=file:///test",
        "name=https://music.test;bad/",
    ] {
        assert!(
            Config::parse(
                ["--web-dir", ".", "--server", value].into_iter().map(String::from),
                |_| None
            )
            .is_err()
        );
    }
    let config = Config::parse(std::iter::empty(), |name| {
        Some(
            match name {
                "AURESTIA_WEB_DIR" => relay.dir.path().to_str().unwrap(),
                "AURESTIA_LISTEN" => "127.0.0.1:8000",
                "AURESTIA_LOCAL_FILES" => "on",
                "AURESTIA_ART_HOST" => "art.test,other.test",
                "AURESTIA_SERVER" => "https://music.test/base",
                _ => return None,
            }
            .to_owned(),
        )
    })
    .unwrap();
    assert_eq!(config.listen.port(), 8000);
    let other = serve(router(config).unwrap()).await;
    let settings = relay.client.get(format!("{other}/aurestia.json")).send().await.unwrap();
    assert_eq!(
        settings.json::<serde_json::Value>().await.unwrap(),
        json!({"localFiles":true,"server":"https://music.test/base"})
    );
}

#[tokio::test]
async fn is_not_an_open_proxy() {
    let relay = Host::new(&["--server", "music=http://127.0.0.1:1/base"]).await;
    for path in [
        "/proxy/server/missing/stream",
        "/proxy/server/missing",
        "/proxy/unknown",
    ] {
        assert_eq!(relay.get(path).await.status(), 404);
    }
    for path in ["/proxy/art", "/proxy/server/music/stream", "/index.html"] {
        let res = relay.client.patch(format!("{}{path}", relay.url)).send().await.unwrap();
        assert_eq!(res.status(), 405);
    }
    for (header, value) in [("sec-fetch-site", "cross-site"), ("sec-fetch-dest", "script")] {
        let res = relay
            .client
            .get(format!("{}/proxy/server/music/stream", relay.url))
            .header(header, value)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 403);
    }
    for path in ["//other.test/path", "/%252e%252e/music", "/a%2fb"] {
        assert_eq!(relay.get(&format!("/proxy/server/music{path}")).await.status(), 400);
    }
}

async fn upstream(req: Request) -> impl IntoResponse {
    let (parts, body) = req.into_parts();
    let headers = parts.headers;
    let fields = json!({
        "method":parts.method.as_str(),
        "uri":parts.uri.to_string(),
        "auth":headers.get("authorization").map(|v| v.to_str().unwrap()),
        "range":headers.get("range").map(|v| v.to_str().unwrap()),
        "extra":headers.contains_key("cookie") || headers.contains_key("x-extra") || headers.contains_key("x-forwarded-for"),
        "body":String::from_utf8(axum::body::to_bytes(body,1024).await.unwrap().to_vec()).unwrap()
    });
    (
        StatusCode::PARTIAL_CONTENT,
        [
            ("content-range", "bytes 4-8/10"),
            ("accept-ranges", "bytes"),
            ("set-cookie", "session=test"),
            ("location", "/elsewhere"),
            ("x-extra", "discard"),
        ],
        axum::Json(fields),
    )
}

#[tokio::test]
async fn server_proxy_adds_nothing() {
    let source = serve(Router::new().fallback(upstream)).await;
    let relay = Host::new(&["--server", &format!("music={source}/base/")]).await;
    let path = "/proxy/server/music/rest/play%20song?item=a%2Bb&item=2";
    let response = relay
        .client
        .post(format!("{}{path}", relay.url))
        .header("range", "bytes=4-8")
        .header("authorization", "Bearer test")
        .header("cookie", "private")
        .header("x-extra", "discard")
        .header("x-forwarded-for", "local")
        .body("form")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 206);
    let headers = response.headers();
    assert_eq!(headers["content-range"], "bytes 4-8/10");
    assert_eq!(headers["accept-ranges"], "bytes");
    assert_eq!(headers["cache-control"], "no-store");
    for field in ["set-cookie", "location", "x-extra"] {
        assert!(!headers.contains_key(field));
    }
    assert_eq!(
        response.json::<serde_json::Value>().await.unwrap(),
        json!({
            "method":"POST","uri":"/base/rest/play%20song?item=a%2Bb&item=2",
            "auth":"Bearer test","range":"bytes=4-8","extra":false,"body":"form"
        })
    );
    assert!(relay.get(path).await.json::<serde_json::Value>().await.unwrap()["auth"].is_null());
}

#[tokio::test]
async fn first_audio_chunk_arrives_before_the_stream_ends() {
    let source = serve(Router::new().fallback(|| async {
        use futures_util::{StreamExt, stream};
        let start = stream::iter([Ok::<_, std::io::Error>(Bytes::from_static(b"audio"))]);
        Body::from_stream(start.chain(stream::pending()))
    }))
    .await;
    let relay = Host::new(&["--server", &format!("music={source}")]).await;
    assert_eq!(
        relay
            .get("/proxy/server/music/audio")
            .await
            .chunk()
            .await
            .unwrap()
            .unwrap(),
        "audio"
    );
}

#[tokio::test]
async fn limits() {
    let relay = Host::new(&[]).await;
    for attempt in 0..61 {
        let res = relay
            .client
            .get(format!("{}/proxy/art?url=https://denied.test/image", relay.url))
            .header("x-forwarded-for", format!("192.0.2.{attempt}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), if attempt < 60 { 403 } else { 429 });
    }
}

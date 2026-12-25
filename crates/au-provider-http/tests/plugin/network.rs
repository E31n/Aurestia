#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::{Secret, Service};
use au_contracts::provider::{MediaProvider, StreamSource};
use au_contracts::rt::{BoxFut, Runtime};
use au_net::http::{BodyStream, Net, NetConfig, Request, Transport, TransportRequest};
use au_provider_http::HttpPluginProvider;
use au_testkit::{FakeRuntime, FixtureServer, Route, START};
use serde_json::json;

use super::{SOURCE, config, connect, manifest, route, stream_request};

// Fixture routes are static. Select the fresh reply on the second call and stall two paths
// without involving a wall clock or relying on the order in which sockets finish.
struct Script {
    fixtures: Arc<Net>,
    requested: AtomicBool,
}

impl Transport for Script {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        assert_eq!(request.service, Service::Source(SOURCE));
        let mut req = Request::new(request.method, request.url, request.service);
        req.body = request.body;
        req.headers = request.headers;
        match req.url.path() {
            "/api/health" | "/api/stream/slow" => return Box::pin(std::future::pending()),
            "/api/stream/song" if self.requested.swap(true, Ordering::Relaxed) => req.url.set_path("/fresh"),
            "/api/changes" if req.url.as_str().ends_with("cursor=next") => req.url.set_path("/last"),
            _ => {}
        }
        Box::pin(self.fixtures.open(req))
    }
}

#[tokio::test]
async fn deadlines_refresh_and_pagination() {
    let mut info = manifest(&["stream"]);
    info["indexable"] = json!(true);
    let server = FixtureServer::start(vec![
        route("/api/manifest", info),
        route(
            "/api/stream/song",
            json!({"url":"https://cdn.invalid/expired","expiresAt":START}),
        ),
        route(
            "/fresh",
            json!({"url":"https://cdn.invalid/fresh","expiresAt":START + 1000}),
        ),
        route(
            "/api/changes",
            json!({"upserts":[],"removed":["back","gone"],"cursor":"next","more":true}),
        ),
        route(
            "/last",
            json!({"upserts":[{"id":"back","title":"Back"}],"removed":[],"cursor":"end","more":false}),
        ),
    ])
    .await;
    let rt = FakeRuntime::new();
    let transport = Arc::new(Script {
        fixtures: Net::new(NetConfig::default(), rt.clone()),
        requested: AtomicBool::new(false),
    });
    let net = Net::new(
        NetConfig {
            transport: Some(transport),
            ..NetConfig::default()
        },
        rt.clone(),
    );
    let plugin = HttpPluginProvider::connect(config(&server), None, net, rt.clone())
        .await
        .expect("connect");
    let req = stream_request();
    let StreamSource::Http { url, .. } = plugin.resolve("song", &req).await.expect("refresh") else {
        panic!("expected HTTP");
    };
    assert_eq!(url.expose(), "https://cdn.invalid/fresh");
    let mut sink = au_testkit::FakeSink::new();
    assert_eq!(plugin.scan(None, &mut sink).await.expect("scan").0, "end");
    assert_eq!(sink.batches()[0].upserts[0].item, "back");
    assert_eq!(sink.batches()[1].removed, ["gone"]);

    let error = rt.block_on(plugin.health()).expect_err("stalled health");
    assert_eq!(error.code, ErrorCode::Timeout);
    assert!(!error.message.contains(server.url().as_str()));
    assert_eq!(rt.mono_ms(), 10_000);
    let error = rt.block_on(plugin.resolve("slow", &req)).expect_err("stalled stream");
    assert_eq!(error.code, ErrorCode::Timeout);
    assert_eq!(rt.mono_ms(), 30_000);
}

#[tokio::test]
async fn redirected_api_response_is_rejected_and_token_stays_at_origin() {
    let other = FixtureServer::start(vec![route("/elsewhere", json!({"ok":true}))]).await;
    let mut info = manifest(&[]);
    info["auth"] = json!("bearer");
    let server = FixtureServer::start(vec![
        route("/api/manifest", info),
        Route::new("/api/health", "")
            .status(302)
            .header("Location", &format!("{}/elsewhere", other.url())),
    ])
    .await;
    let plugin = connect(config(&server), Some(Secret::new("example-token")), FakeRuntime::new())
        .await
        .expect("connect");
    let error = plugin.health().await.expect_err("cross-origin response");
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(!error.message.contains("example-token"));
    assert!(other.requests().iter().all(|r| r.header("authorization").is_none()));
}

#[tokio::test]
async fn http_errors_keep_status_without_echoing_the_server() {
    let server = FixtureServer::start(vec![
        route("/api/manifest", manifest(&["search"])),
        route("/api/health", json!({"ok":false,"message":"sensitive"})),
        Route::new("/api/search", "sensitive")
            .status(429)
            .header("Retry-After", "2"),
    ])
    .await;
    let plugin = connect(config(&server), Some(Secret::new("unused")), FakeRuntime::new())
        .await
        .expect("connect");
    let error = plugin.health().await.expect_err("unhealthy");
    assert_eq!(error.code, ErrorCode::Offline);
    assert!(!error.message.contains("sensitive"));
    let error = plugin.search("term", 1).await.expect_err("busy");
    assert_eq!(
        error.code,
        ErrorCode::RateLimited {
            retry_after_ms: Some(2000)
        }
    );
    assert!(!error.message.contains("sensitive"));
    assert_eq!(error.source, Some(SOURCE));
    let calls = server.requests();
    assert_eq!(calls.len(), 3);
    assert!(calls.iter().all(|request| request.header("authorization").is_none()));
}

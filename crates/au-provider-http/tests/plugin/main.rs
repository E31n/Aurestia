#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod catalog;
mod changes;
mod network;
mod writes;

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::model::Codec;
use au_contracts::platform::Secret;
use au_contracts::provider::{
    Capabilities, MediaProvider, SourceConfig, SourceKind, StreamRequest, StreamSource, SyncCursor,
};
use au_net::http::{Net, NetConfig};
use au_provider_http::HttpPluginProvider;
use au_testkit::{FakeRuntime, FakeSink, FixtureServer, Route, START};
use serde_json::{Value, json};

const SOURCE: SourceId = SourceId(7);

fn manifest(features: &[&str]) -> Value {
    json!({
        "asp": 1, "id": "org.example.music", "name": "Example", "version": "1.0",
        "auth": "none", "capabilities": features, "indexable": false
    })
}

fn route(path: &str, reply: Value) -> Route {
    Route::new(path, reply.to_string()).kind("application/json")
}

fn config(server: &FixtureServer) -> SourceConfig {
    SourceConfig {
        id: SOURCE,
        kind: SourceKind::HttpPlugin,
        name: "Music".into(),
        enabled: true,
        priority: 0,
        base_url: Some(format!("{}/api/", server.url())),
        username: None,
        options: json!({}),
    }
}

async fn connect(
    cfg: SourceConfig,
    token: Option<Secret>,
    rt: Arc<FakeRuntime>,
) -> Result<HttpPluginProvider, CoreError> {
    HttpPluginProvider::connect(cfg, token, Net::new(NetConfig::default(), rt.clone()), rt).await
}

async fn setup(info: Value, mut routes: Vec<Route>) -> (FixtureServer, HttpPluginProvider) {
    routes.push(route("/api/manifest", info));
    let server = FixtureServer::start(routes).await;
    let provider = connect(config(&server), None, FakeRuntime::new())
        .await
        .expect("connect");
    (server, provider)
}

#[tokio::test]
async fn manifest_drives_capabilities() {
    let mut info = manifest(&["search", "stream", "lyrics", "unknown", "ratings"]);
    info["future"] = json!({"extra": 1});
    let (server, plugin) = setup(info, vec![route("/api/health", json!({"ok":true,"message":null}))]).await;
    assert_eq!(plugin.source(), SOURCE);
    assert_eq!(plugin.kind(), SourceKind::HttpPlugin);
    assert_eq!(plugin.capabilities(), Capabilities::LIVE_SEARCH | Capabilities::LYRICS);
    let health = plugin.health().await.expect("health");
    assert_eq!(health.server_name, "Example");
    assert_eq!(health.server_version.as_deref(), Some("1.0"));
    assert_eq!(health.capabilities, plugin.capabilities());
    assert_eq!(
        plugin.set_liked("id", true).await.expect_err("no likes").code,
        ErrorCode::Unsupported
    );
    assert_eq!(
        plugin.playlists().await.expect_err("no lists").code,
        ErrorCode::Unsupported
    );
    assert_eq!(server.requests().len(), 2);
}

#[tokio::test]
async fn not_indexable_is_never_scanned() {
    let (server, plugin) = setup(manifest(&["indexable", "changeFeed"]), vec![]).await;
    let mut sink = FakeSink::new();
    let cursor = SyncCursor("unchanged".into());
    assert_eq!(
        plugin.scan(Some(cursor.clone()), &mut sink).await.expect("skip"),
        cursor
    );
    assert!(sink.batches().is_empty());
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn newer_protocol_is_explained() {
    let server = FixtureServer::start(vec![route("/api/manifest", json!({"asp":2}))]).await;
    let Err(error) = connect(config(&server), None, FakeRuntime::new()).await else {
        panic!("accepted a future protocol");
    };
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert!(error.message.to_lowercase().contains("update"));
    assert_eq!(error.source, Some(SOURCE));
}

#[tokio::test]
async fn other_sources_are_never_mentioned() {
    let mut info = manifest(&["search"]);
    info["auth"] = json!("bearer");
    let server = FixtureServer::start(vec![
        route("/api/manifest", info),
        route("/api/health", json!({"ok": true})),
        route("/api/search", json!({"items": []})),
    ])
    .await;
    let mut cfg = config(&server);
    cfg.name = "unrelated-name".into();
    cfg.username = Some("unrelated-user".into());
    cfg.options = json!({"other": {"url": "https://unrelated.invalid", "token": "unrelated-token"}});
    let plugin = connect(cfg, Some(Secret::new("example-token")), FakeRuntime::new())
        .await
        .expect("connect");
    plugin.health().await.expect("authenticated");
    plugin.search("a&b", 1).await.expect("search");
    let calls = server.requests();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].header("authorization"), None);
    for call in &calls[1..] {
        assert_eq!(call.header("authorization"), Some("Bearer example-token"));
    }
    for call in calls {
        assert!(!call.target.contains("unrelated"));
        assert!(!call.target.contains("example-token"));
        assert!(call.headers.iter().all(|(_, v)| !v.contains("unrelated")));
        assert!(call.body.is_empty());
    }
}

fn stream_request() -> StreamRequest {
    StreamRequest {
        max_kbps: Some(256),
        accept: vec![Codec::Opus, Codec::Mp3],
        start_ms: 0,
    }
}

#[tokio::test]
async fn stream_url_rules() {
    let server = FixtureServer::start(vec![
        route("/api/manifest", manifest(&["stream"])),
        route("/api/stream/bad", json!({"url":"http://elsewhere.invalid/secret"})),
        route("/api/stream/local", json!({"url":"http://127.0.0.1/file"})),
        route(
            "/api/stream/unsafe",
            json!({"url":"https://cdn.invalid/file", "headers":{"Host":"other"}}),
        ),
        route(
            "/api/stream/song",
            json!({
                "url":"https://cdn.invalid/a?key=hidden", "headers":{"X-Key":"hidden"}, "codec":"opus",
                "supportsRange":true, "contentLength":42, "expiresAt":START + 10, "bitrateKbps":160
            }),
        ),
    ])
    .await;
    let rt = FakeRuntime::new();
    let plugin = connect(config(&server), None, rt.clone()).await.expect("connect");
    let req = stream_request();
    let error = plugin.resolve("bad", &req).await.expect_err("cross-host HTTP");
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(error.message.contains("https") && error.message.contains("host"));
    assert!(!error.message.contains("elsewhere") && !error.message.contains("secret"));
    assert!(plugin.resolve("unsafe", &req).await.is_err());
    plugin.resolve("local", &req).await.expect("same host");
    let source = plugin.resolve("song", &req).await.expect("resolve");
    assert!(!format!("{source:?}").contains("hidden"));
    let StreamSource::Http {
        headers,
        format,
        expires_at,
        supports_range,
        content_length,
        ..
    } = source
    else {
        panic!("expected HTTP");
    };
    assert!(supports_range);
    assert_eq!(content_length, Some(42));
    assert_eq!(expires_at, Some(START + 10));
    assert_eq!(format.codec, Codec::Opus);
    assert_eq!(format.bitrate_kbps, Some(160));
    assert_eq!(headers[0].value.expose(), "hidden");
    rt.advance_ms(10);
    assert_eq!(
        plugin.resolve("song", &req).await.expect_err("still expired").code,
        ErrorCode::MediaUnplayable
    );
    let calls = server.requests();
    let songs: Vec<_> = calls.iter().filter(|r| r.target.ends_with("/song")).collect();
    assert_eq!(songs.len(), 3, "resolve again and retry an already expired reply once");
    assert_eq!(songs[0].method, "POST");
    assert_eq!(
        serde_json::from_slice::<Value>(&songs[0].body).expect("JSON"),
        json!({"maxKbps":256,"accept":["opus","mp3"]})
    );
}

#[tokio::test]
async fn hostile_replies() {
    let deep = format!(
        r#"{{"items":[],"future":{}0{}}}"#,
        "[".repeat(10_000),
        "]".repeat(10_000)
    );
    let million = format!(
        r#"{{"items":[{{"id":"p","name":"a","items":[{}"b"]}}]}}"#,
        "\"a\",".repeat(999_999)
    );
    let (server, plugin) = setup(
        manifest(&["playlistsRead", "search"]),
        vec![
            Route::new("/api/tracks/huge", vec![b' '; 50 * 1024 * 1024]),
            Route::new("/api/playlists", million),
            Route::new("/api/tracks/html", "<html>private details</html>").kind("text/html"),
            Route::new("/api/search", deep),
            route(
                "/api/tracks/text",
                json!({"id":"text", "title":format!("a\u{0}\nb{}", "曲".repeat(5000))}),
            ),
        ],
    )
    .await;
    assert_eq!(
        plugin.track("huge").await.expect_err("size").code,
        ErrorCode::InvalidInput
    );
    assert_eq!(plugin.playlists().await.expect_err("count").code, ErrorCode::Corrupt);
    let error = plugin.track("html").await.expect_err("HTML");
    assert_eq!(error.code, ErrorCode::Corrupt);
    assert!(!error.message.contains("private"));
    assert_eq!(plugin.search("x", 1).await.expect_err("depth").code, ErrorCode::Corrupt);
    let track = plugin.track("text").await.expect("plain title");
    assert!(!track.title.chars().any(char::is_control));
    assert!(track.title.starts_with("ab") && track.title.chars().count() <= 1024);
    assert_eq!(server.requests().len(), 6);
}

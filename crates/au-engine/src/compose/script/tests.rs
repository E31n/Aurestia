//! A script from the outside: over HTTP, as the source behind it asks.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use au_contracts::error::CoreError;
use au_contracts::ids::WidgetId;
use au_contracts::platform::{SecretStore as _, Service};
use au_contracts::rt::BoxFut;
use au_net::http::{BodyStream, Headers, Net, NetConfig, Response as NetResponse, Transport, TransportRequest};
use au_platform::runtime::TokioRuntime;
use au_platform::secrets::{KeyringSecrets, MemoryKeychain};

use super::*;

const MAIN: &str = r#"
const API = "https://api.example.com";
let calls = 0;
export default {
  search({ query, limit }) {
    const reply = aurestia.http(`${API}/search?q=${encodeURIComponent(query)}`, { headers: { "X-Key": aurestia.settings.key } });
    if (!reply.ok) throw aurestia.error("unavailable", `the site answered ${reply.status}`);
    return reply.json().slice(0, limit);
  },
  track: ({ id }) => id === "1" ? { id, title: "One", artists: ["A"] } : null,
  async stream({ id, maxKbps, accept }) { return { url: `https://cdn.example.com/${id}/${maxKbps}/${accept.join()}`, codec: "opus" }; },
  lyrics: () => aurestia.http("https://elsewhere.example.org/words").json(),
  similar({ id }) {
    if (id === "loop") for (;;);
    if (id === "bug") return nothing.here;
    if (id === "slow") return aurestia.http(`${API}/slow`, { secondAfterMs: 50, keepMs: 60_000 }).json();
    if (id === "sleep") aurestia.sleep(700);
    return [{ id: String(++calls), score: 1 }];
  },
  refresh() {
    const before = aurestia.store.get("songs")?.length ?? 0;
    aurestia.store.set("songs", [...Array(before + 1).keys()]);
    aurestia.secrets.set("ticket", `t${before}`);
    if (before === 2) throw aurestia.error("unavailable", "enough");
  },
  changes: ({ cursor }) => ({ upserts: [], removed: aurestia.store.get("songs").map(String), cursor: aurestia.secrets.get("ticket") + cursor, more: false }),
  page({ path, query, address }) {
    if (path === "/go") return { to: "https://accounts.example.com/?back=" + encodeURIComponent(address + "/back") };
    if (path === "/bad") return { to: "javascript:alert(1)", html: "stay" };
    return path === "/setup" ? `<h1>Hello ${query.name}</h1>` : null;
  },
};"#;

/// Two hosts of a small internet.
#[derive(Default)]
struct Web(Arc<AtomicUsize>);

impl Transport for Web {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        Box::pin(async move {
            let nth = self.0.fetch_add(1, Ordering::SeqCst);
            let (status, body) = match request.url.path() {
                "/search" if request.url.query() == Some("q=broken") => (503, "try later".to_owned()),
                "/search" => {
                    assert_eq!(request.headers.get("x-key"), Some("secret"));
                    let title = request.url.query().unwrap_or_default().to_owned();
                    let songs: Vec<Value> = (0..3)
                        .map(|n| json!({ "id": n.to_string(), "title": title, "artists": ["A"] }))
                        .collect();
                    (200, Value::from(songs).to_string())
                }
                "/cached" if request.url.query() == Some("fail") => (503, "busy".to_owned()),
                "/cached" => (200, nth.to_string()),
                "/slow" => {
                    // The first one hangs. Only a second request finds a quick server.
                    let wait = if nth == 0 { 30_000 } else { 5 };
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                    (200, json!([{ "id": "near", "score": 1 }]).to_string())
                }
                path => panic!("nobody should ask for {path}"),
            };
            let body = futures_util::stream::iter([Ok(body.into_bytes())]);
            Ok(BodyStream::from_stream(status, request.url, Headers::new(), body))
        })
    }
}

struct Kit {
    port: u16,
    plugin: Arc<Plugin>,
    asked: Arc<AtomicUsize>,
    secrets: Arc<KeyringSecrets>,
    data: tempfile::TempDir,
    client: Arc<Net>,
    _server: tokio::task::JoinHandle<()>,
}

async fn load(main: &str) -> Result<Kit, String> {
    let rt = TokioRuntime::new().map_err(|error| error.message)?;
    let web = Web::default();
    let asked = web.0.clone();
    let cfg = NetConfig {
        transport: Some(Arc::new(web)),
        ..NetConfig::default()
    };
    let data = tempfile::tempdir().map_err(|error| error.to_string())?;
    let secrets = Arc::new(KeyringSecrets::with_keychain(
        Arc::new(MemoryKeychain::default()),
        data.path(),
    ));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|error| error.to_string())?;
    let port = listener.local_addr().map_err(|error| error.to_string())?.port();
    let world = World {
        id: "radio".into(),
        me: json!({ "id": "radio", "name": "Radio", "version": "1", "settings": { "key": "secret" }, "address": "http://127.0.0.1:1" }),
        hosts: vec!["api.example.com".into(), "*.example.net".into()],
        service: Service::Widget(WidgetId("plugin.radio".into())),
        net: Net::new(cfg, rt.clone()),
        rt: rt.clone(),
        tokio: tokio::runtime::Handle::current(),
        secrets: secrets.clone(),
        data: data.path().join("radio"),
        written: Mutex::default(),
        remembered: Mutex::default(),
    };
    let plugin = Plugin::load(world, main.to_owned(), "token".into()).await?;
    let server = tokio::spawn(plugin.clone().serve(listener));
    Ok(Kit {
        port,
        plugin,
        asked,
        secrets,
        data,
        client: Net::new(NetConfig::default(), rt),
        _server: server,
    })
}

impl Kit {
    #[expect(clippy::expect_used, reason = "the local test server must return a response")]
    async fn send(&self, method: au_net::http::Method, path: &str, token: &str, body: &str) -> NetResponse {
        let url = format!("http://127.0.0.1:{}{path}", self.port)
            .parse()
            .expect("an address");
        let mut request = au_net::http::Request::new(method, url, Service::Source(au_contracts::ids::SourceId(1)));
        request.headers.insert("authorization", format!("Bearer {token}"));
        request.body = body.into();
        request.any_status = true;
        self.client.send(request).await.expect("an answer")
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        let answer = self.send(au_net::http::Method::Get, path, "token", "").await;
        (answer.status, answer.json().unwrap_or(Value::Null))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn video_search_distinguishes_user_queries_from_matching() {
    let kit = load(
        r#"export default {
        videoSearch: true,
        search: ({songsOnly}) => [{ id: "one", title: "Demo", video: !songsOnly }]
    }"#,
    )
    .await
    .expect("video plugin");
    assert_eq!(
        kit.get("/manifest").await.1["capabilities"],
        json!(["search", "videoSearch"])
    );
    assert_eq!(kit.get("/search?q=demo").await.1["items"][0]["video"], true);
    assert_eq!(
        kit.get("/search?q=demo&songsOnly=1").await.1["items"][0]["video"],
        false
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_script_answers_like_any_other_plugin() {
    let kit = load(MAIN).await.expect("it loads");
    let (_, manifest) = kit.get("/manifest").await;
    assert_eq!(
        manifest["capabilities"],
        json!(["search", "stream", "lyrics", "similar"])
    );
    assert_eq!(
        (&manifest["asp"], &manifest["indexable"], &manifest["auth"]),
        (&json!(1), &json!(true), &json!("bearer"))
    );
    assert_eq!(kit.get("/health").await.1["ok"], true);

    let (status, found) = kit.get("/search?q=a%20%26%20b&limit=2").await;
    assert_eq!((status, found["items"].as_array().map(Vec::len)), (200, Some(2)));
    assert_eq!(found["items"][0]["title"], "q=a%20%26%20b");
    assert_eq!(kit.get("/search?q=broken").await.0, 503);
    assert_eq!(kit.get("/tracks/1").await.1["title"], "One");
    assert_eq!(kit.get("/tracks/2").await.0, 404);
    assert_eq!(kit.get("/albums/2").await.0, 501);

    let body = r#"{"maxKbps":256,"accept":["opus","mp3"]}"#;
    let stream = kit
        .send(au_net::http::Method::Post, "/stream/a%2Fb=c", "token", body)
        .await;
    let stream: Value = stream.json().expect("JSON");
    assert_eq!(stream["url"], "https://cdn.example.com/a/b=c/256/opus,mp3");
}

#[tokio::test(flavor = "multi_thread")]
async fn it_gets_no_further_than_it_may() {
    let kit = load(MAIN).await.expect("it loads");
    for path in ["/health", "/search?q=a", "/changes"] {
        let answer = kit.send(au_net::http::Method::Get, path, "guess", "").await;
        assert_eq!(answer.status, 401, "{path} without the token");
    }
    let (status, error) = kit.get("/lyrics/1").await;
    assert_eq!(status, 400, "a host that is not in its list");
    assert!(
        error["message"]
            .as_str()
            .is_some_and(|text| text.contains("elsewhere.example.org")),
        "{error}"
    );
    assert_eq!(kit.asked.load(Ordering::SeqCst), 0);

    // A mistake, then an endless loop. The next call finds a new instance.
    let (status, error) = kit.get("/similar/bug").await;
    assert_eq!((status, &error["message"]), (500, &json!("the plugin failed")));
    let (status, error) = kit.get("/similar/loop").await;
    // Which limit comes first depends on the computer.
    let stopped = ["the script took too long", "the script did too much at once"];
    assert!(
        status == 500 && stopped.iter().any(|text| error["message"] == *text),
        "{error}"
    );
    assert_eq!(
        kit.get("/similar/1").await,
        (200, json!({ "items": [{ "id": "1", "score": 1 }], "cursor": null }))
    );

    let world = &kit.plugin.world;
    let door = |url: &str| Door(world.clone()).ask_text(url);
    for url in [
        "http://api.example.com/",
        "https://api.example.com:8443/",
        "https://example.net/",
        "https://evilexample.net/",
        "https://127.0.0.1/",
        "https://api.example.com.evil.org/",
        "file:///etc/passwd",
        "https://api.example.com@evil.org/",
    ] {
        assert!(door(url).contains("\"error\""), "{url}");
    }
}

impl Door {
    fn ask_text(&mut self, url: &str) -> String {
        let ask = json!({ "what": "http", "url": url, "method": "GET", "headers": {}, "body": null }).to_string();
        // Off the threads of the runtime, where a script would be.
        thread::scope(|scope| {
            scope
                .spawn(|| au_script::Host::ask(self, &ask))
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_it_keeps_is_there_in_every_instance() {
    let kit = load(MAIN).await.expect("it loads");
    kit.plugin.refresh().await.expect("the first time");
    assert_eq!(kit.get("/changes?cursor=x").await.1["removed"], json!(["0"]));
    let both = tokio::join!(kit.get("/similar/sleep"), kit.plugin.refresh());
    assert!(both.1.is_ok());
    let all = tokio::join!(kit.get("/changes"), kit.get("/changes"), kit.get("/changes"));
    for (_, answer) in [all.0, all.1, all.2] {
        assert_eq!(
            (&answer["removed"], &answer["cursor"]),
            (&json!(["0", "1"]), &json!("t1"))
        );
    }
    let kept = kit.secrets.get("plugin:radio:own:ticket").await.expect("a keychain");
    assert_eq!(kept.map(|secret| secret.expose().to_owned()), Some("t1".into()));
    assert_eq!(kit.plugin.refresh().await, Err("enough".into()));
    let files: Vec<_> = std::fs::read_dir(kit.data.path().join("radio"))
        .expect("its folder")
        .flatten()
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn abandoning_a_call_does_not_free_its_busy_worker() {
    let kit = load(MAIN).await.expect("it loads");
    // Hold the submitted job until the caller is gone, just as a worker waiting for the network would.
    let (sender, jobs) = mpsc::channel();
    kit.plugin.keep(Worker(sender));
    let mut call = Box::pin(kit.plugin.ask(json!({ "what": "refresh" })));
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(call.as_mut().poll(&mut context).is_pending());
    let job = jobs.try_recv().expect("a submitted call");
    drop(call);
    assert_eq!(kit.plugin.room.available_permits(), MOST_WORKERS - 1);
    drop(job);
    assert_eq!(kit.plugin.room.available_permits(), MOST_WORKERS);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_successful_answers_are_kept_for_the_requested_time() {
    let kit = load(
        r#"
        export default {
          track({id}) {
            const keepMs = id === "short" ? 1 : 60000;
            const reply = aurestia.http("https://api.example.com/cached?" + id, {keepMs});
            return {id, title: reply.text()};
          }
        }
    "#,
    )
    .await
    .expect("it loads");
    for _ in 0..2 {
        assert_eq!(kit.get("/tracks/fail").await.1["title"], "busy");
    }
    assert_eq!(kit.asked.load(Ordering::SeqCst), 2);
    assert_eq!(kit.get("/tracks/short").await.1["title"], "2");
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(kit.get("/tracks/short").await.1["title"], "3");
    for _ in 0..2 {
        assert_eq!(kit.get("/tracks/long").await.1["title"], "4");
    }
    assert_eq!(kit.asked.load(Ordering::SeqCst), 5);
    for index in 0..=MOST_WORKERS {
        assert_eq!(kit.get(&format!("/tracks/{index}")).await.0, 200);
    }
    assert_eq!(kit.plugin.world.remembered.lock().unwrap().len(), MOST_WORKERS);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_site_holds_nobody_up() {
    let kit = load(MAIN).await.expect("it loads");
    let begun = Instant::now();
    let near = json!({ "items": [{ "id": "near", "score": 1 }], "cursor": null });
    assert_eq!(kit.get("/similar/slow").await, (200, near.clone()));
    assert!(
        begun.elapsed() < Duration::from_secs(5),
        "the second request was the quick one"
    );
    assert_eq!(kit.get("/similar/slow").await, (200, near));
    assert_eq!(kit.asked.load(Ordering::SeqCst), 2, "the answer is remembered");

    let begun = Instant::now();
    let (slow, quick) = tokio::join!(kit.get("/similar/sleep"), async {
        let answer = kit.get("/tracks/1").await;
        (answer, begun.elapsed())
    });
    assert_eq!((slow.0, quick.0.0), (200, 200));
    assert!(quick.1 < Duration::from_millis(600), "{:?}", quick.1);
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_are_for_the_browser_and_give_nothing_away() {
    let kit = load(MAIN).await.expect("it loads");
    let get = |path: &'static str| kit.send(au_net::http::Method::Get, path, "", "");
    let page = get("/setup?name=you").await;
    assert_eq!(
        (page.status, page.text().expect("text").as_str()),
        (200, "<h1>Hello you</h1>")
    );
    assert!(
        page.headers
            .get("content-security-policy")
            .is_some_and(|rules| rules.contains("default-src 'none'"))
    );
    assert_eq!(get("/nothing").await.status, 404);
    let bad = get("/bad").await;
    assert_eq!((bad.status, bad.headers.get("location")), (200, None));

    let call = json!({ "what": "page", "path": "/go", "query": BTreeMap::<String, String>::new() });
    let go = page_of(&kit, call).await;
    assert_eq!(go.status(), 302);
    assert_eq!(
        go.headers()["location"],
        "https://accounts.example.com/?back=http%3A%2F%2F127.0.0.1%3A1%2Fback"
    );
}

async fn page_of(kit: &Kit, call: Value) -> Response<Body> {
    page(kit.plugin.ask(call).await)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_script_says_what_is_wrong() {
    let said = |main: &'static str| async move { load(main).await.err().unwrap_or_default() };
    assert!(said("export default {\n  search( {").await.contains("main.js:2"));
    assert!(said("export const a = 1").await.contains("default"));
    assert!(said("for (;;); export default {}").await.starts_with("the script "));
}

/// For authors: a real plugin against the real internet. `AURESTIA_TRY=<folder> AURESTIA_ASK="/search?q=a /stream/1"`,
/// with `cargo test -p au-engine --lib try_a_plugin -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a plugin and the internet"]
async fn try_a_plugin() {
    let folder = std::path::PathBuf::from(std::env::var("AURESTIA_TRY").expect("AURESTIA_TRY"));
    let read = |name: &str| std::fs::read_to_string(folder.join(name)).expect("a file of the plugin");
    let manifest: Value = serde_json::from_str(&read("plugin.json")).expect("JSON");
    let rt = TokioRuntime::new().expect("a runtime");
    let secrets = tempfile::tempdir().expect("a folder");
    let data = std::env::temp_dir()
        .join("aurestia-try")
        .join(manifest["id"].as_str().expect("an id"));
    let world = World {
        id: "try".into(),
        me: json!({ "id": "try", "name": "Try", "version": "1", "settings": {}, "address": "http://127.0.0.1:1" }),
        hosts: serde_json::from_value(manifest["hosts"].clone()).expect("hosts"),
        service: Service::Widget(WidgetId("plugin.try".into())),
        net: Net::new(NetConfig::default(), rt.clone()),
        rt,
        tokio: tokio::runtime::Handle::current(),
        secrets: Arc::new(KeyringSecrets::with_keychain(
            Arc::new(MemoryKeychain::default()),
            secrets.path(),
        )),
        data,
        written: Mutex::default(),
        remembered: Mutex::default(),
    };
    let plugin = Plugin::load(world, read("main.js"), String::new())
        .await
        .expect("it loads");
    let begun = Instant::now();
    eprintln!("refresh: {:?} in {:?}", plugin.refresh().await, begun.elapsed());
    for asked in std::env::var("AURESTIA_ASK").unwrap_or_default().split(' ') {
        let (path, query) = asked.split_once('?').unwrap_or((asked, ""));
        let query: BTreeMap<String, String> = form_urlencoded::parse(query.as_bytes()).into_owned().collect();
        let path: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let body = json!({ "maxKbps": 320, "accept": ["opus", "aac", "mp3", "flac", "wav"] });
        let begun = Instant::now();
        let answer = plugin
            .ask(json!({ "what": "call", "path": path, "query": query, "body": body }))
            .await;
        let took = begun.elapsed();
        match answer {
            Ok(answer) => {
                let text: String = answer.json.unwrap_or_default().to_string().chars().take(420).collect();
                eprintln!("{asked}: {} in {took:?}\n   {text}", answer.status);
            }
            Err(error) => eprintln!("{asked}: {error}"),
        }
    }
}

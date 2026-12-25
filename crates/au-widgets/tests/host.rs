//! The widget host, with a runner that can only use what a guest would get.
#![cfg(test)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use au_contracts::engine::{
    Bookmark, EngineApi as _, Intent, LibrarySlice, PlayTarget, Query, QueryResult, QueueIntent, Slices, SourceState,
    SourceStatus, SourcesSlice, UiRequest,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{Action, ArtRef, ArtState, Size};
use au_contracts::ids::{BookmarkId, SourceId, TrackId};
use au_contracts::platform::{Dirs, Files, Service};
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_contracts::rt::BoxFut;
use au_contracts::widget::{Block, Permission, TextValue, WidgetOrigin, WidgetSource, WidgetState};
use au_net::http::{BodyStream, Headers, Net, NetConfig, Transport, TransportRequest};
use au_testkit::{FakeEngine, FakeFiles, FakeRuntime};
use au_widgets::catalog::{AppData, Resolved};
use au_widgets::host::{
    PERMISSIONS_EN, RenderCtx, Script, ScriptError, ScriptRunner, Storage, WidgetHost, permission_key,
};
use au_widgets::install::Installer;
use serde_json::{Value, json};

const SIZE: Size = Size { w: 14.0, h: 10.0 };
const ID: &str = "dev.example.tile";
const TOPICS: [&str; 8] = [
    "playing",
    "queue",
    "lyrics",
    "library",
    "stats",
    "sources",
    "downloads",
    "sound",
];

struct Source(Arc<FakeEngine>);

impl AppData for Source {
    fn slices(&self) -> &Slices {
        self.0.slices()
    }

    fn query(&self, q: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        self.0.query(q)
    }

    fn art(&self, _: &ArtRef) -> ArtState {
        ArtState::Loading {
            fallback: "test".into(),
        }
    }

    fn mono_ms(&self) -> u64 {
        self.0.mono_ms()
    }
}

fn dirs() -> Dirs {
    Dirs {
        data: "/data".into(),
        cache: "/cache".into(),
        logs: "/logs".into(),
    }
}

fn manifest(id: &str, uses: &[&str], view: Value) -> Value {
    let mut raw = json!({
        "schema":1, "id":id, "name":"Example", "version":"1.0.0", "author":"Test", "license":"MIT",
        "size":{"min":[3,3],"default":[14,10],"max":[40,40]}, "uses":uses,
    });
    if view.is_null() {
        raw["main"] = json!("main.js");
    } else {
        raw["view"] = view;
    }
    raw
}

fn grants(names: &[&str]) -> Vec<Permission> {
    names.iter().map(|name| Permission::from((*name).to_string())).collect()
}

struct Runner;
struct Guest {
    program: String,
    count: usize,
}

impl ScriptRunner for Runner {
    fn load(&self, main: &str) -> Result<Box<dyn Script>, ScriptError> {
        Ok(Box::new(Guest {
            program: main.into(),
            count: 0,
        }))
    }
}

impl Script for Guest {
    fn render<'a>(&'a mut self, ctx: &'a RenderCtx) -> BoxFut<'a, Result<Value, ScriptError>> {
        Box::pin(async move {
            self.count += 1;
            let value = match self.program.as_str() {
                "context" => {
                    let mut keys: Vec<_> = ctx.values().as_object().expect("context").keys().cloned().collect();
                    keys.sort();
                    keys.join(",")
                }
                "sources" => {
                    let all = ctx.values().to_string();
                    for secret in ["private.example.org", "guest-user", "/private/music"] {
                        assert!(!all.contains(secret));
                    }
                    ctx.values()["sources"].to_string()
                }
                "picture" => return Ok(json!({"kind":"picture","art":{"kind":"ready","path":"/private/music"}})),
                "kill" if ctx.values()["config"]["kill"] == true => return Err(ScriptError::Killed("too long".into())),
                "get" => {
                    let mut headers = Headers::new();
                    headers.insert("CoOkIe", "private");
                    headers.insert("Cookie2", "private");
                    headers.insert("Host", "other.example");
                    headers.insert("Accept", "application/json");
                    match ctx
                        .get(ctx.values()["config"]["url"].as_str().expect("url"), headers)
                        .await
                    {
                        Ok(_) => "ok".into(),
                        Err(e) => format!("{:?}", e.code),
                    }
                }
                "storage" => {
                    let config = &ctx.values()["config"];
                    if let Some(n) = config["write"].as_u64() {
                        match ctx.store("../key", json!("a".repeat(n as usize))).await {
                            Ok(()) => "ok".into(),
                            Err(e) => format!("{:?}", e.code),
                        }
                    } else {
                        match ctx.read("../key").await {
                            Ok(Some(text)) => text.as_str().expect("stored text").len().to_string(),
                            Ok(None) => "empty".into(),
                            Err(e) => format!("{:?}", e.code),
                        }
                    }
                }
                _ => format!("{}-{}", self.count, ctx.values()["size"]["w"].as_f64().expect("width")),
            };
            Ok(json!({"kind":"text","value":value,"press":"go","hold":"links"}))
        })
    }

    fn press<'a>(&'a mut self, id: &'a str, _: &'a RenderCtx) -> BoxFut<'a, Result<Vec<Action>, ScriptError>> {
        let actions = if id == "links" {
            let mut link = Action::new("web.open");
            link.args = json!({"url":"https://example.org/"});
            vec![link; 5]
        } else {
            vec![Action::new("playback.toggle"); 6]
        };
        Box::pin(std::future::ready(Ok(actions)))
    }
}

struct Rig {
    engine: Arc<FakeEngine>,
    host: WidgetHost,
}

impl Rig {
    fn new(net: Option<Arc<Net>>) -> Self {
        let engine = FakeEngine::new();
        let source = Arc::new(Source(engine.clone()));
        let storage = Storage::new(FakeFiles::new(), dirs());
        let host = WidgetHost::new(source, net, storage).with_runner(Some(Arc::new(Runner)));
        Self { engine, host }
    }

    fn script(&mut self, id: &str, program: &str, uses: &[&str], allowed: &[&str]) {
        self.host
            .register(
                &manifest(id, uses, Value::Null),
                WidgetOrigin::Installed,
                &grants(allowed),
                Some(program.into()),
            )
            .expect("register");
    }

    fn drain(&mut self) -> Vec<Resolved> {
        let mut effects = Vec::new();
        let rt = FakeRuntime::new();
        while let Some(actions) = rt.block_on(self.host.step()) {
            effects.extend(actions);
        }
        effects
    }

    fn mount(&mut self, instance: &str, id: &str, config: Value) -> String {
        self.host.mount(instance, id, SIZE, config).expect("mount");
        assert!(self.drain().is_empty());
        self.text(instance)
    }

    fn text(&mut self, instance: &str) -> String {
        let frame = self.host.frame(instance).borrow().clone();
        match &frame.root.block {
            Block::Text {
                value: TextValue::Fixed(text),
                ..
            } => text.clone(),
            block => panic!("expected text, got {block:?}"),
        }
    }
}

#[test]
fn missing_permission_is_empty() {
    let mut rig = Rig::new(None);
    for (topic, field) in TOPICS.iter().zip([
        "active", "count", "state", "tracks", "plays", "online", "count", "volume",
    ]) {
        let raw = manifest(
            ID,
            &[*topic],
            json!({"kind":"text","value":format!("{{{topic}.{field}}}")}),
        );
        rig.host
            .register(&raw, WidgetOrigin::Installed, &[], None)
            .expect("blocks");
        assert_eq!(rig.mount("a", ID, json!({})), "");
        rig.host.unmount("a");
    }
    rig.script(ID, "context", &TOPICS, &[]);
    // A full context is longer than a text block, so check the keys in the guest.
    assert_eq!(
        rig.mount("a", ID, json!({})),
        "config,data,now,size,system,theme,utcOffset"
    );
    assert!(rig.engine.asked().is_empty());
}

#[test]
fn actions_need_their_permission() {
    let mut rig = Rig::new(None);
    let raw = manifest(
        ID,
        &["do:app", "do:playback"],
        json!({
            "kind":"text","value":"act","press":"playback.toggle","hold":{"name":"app.command","args":{"id":"demo"}}
        }),
    );
    let allowed = grants(&["do:app"]);
    rig.host
        .register(&raw, WidgetOrigin::Installed, &allowed, None)
        .expect("blocks");
    rig.mount("a", ID, json!({}));
    assert!(rig.host.press("a", "playback.toggle").is_empty());
    let hold = rig.host.frame("a").borrow().root.common.hold.clone().expect("command");
    assert!(matches!(rig.host.press("a", &hold).as_slice(),
        [Resolved::Screen(UiRequest::Command { grants: Some(actual), .. })] if actual == &allowed));
    rig.host.unmount("a");
    rig.script(ID, "actions", &["do:playback"], &[]);
    rig.mount("a", ID, json!({}));
    assert!(rig.host.press("a", "go").is_empty());
    assert!(rig.drain().is_empty());
    let both = ["do:app", "do:playback"];
    rig.script(ID, "actions", &both, &both);
    assert!(rig.drain().is_empty());
    assert!(rig.host.press("a", "forged").is_empty());
    assert!(rig.drain().is_empty());
    assert!(rig.host.press("a", "go").is_empty());
    assert_eq!(rig.drain().len(), 4);
    assert!(rig.host.press("a", "links").is_empty());
    assert!(matches!(
        rig.drain().as_slice(),
        [Resolved::Screen(UiRequest::Browse { ask: true, .. })]
    ));
    assert!(!rig.host.widgets().borrow().problems["a"].is_empty());
}

#[test]
fn runs_only_on_relevant_change() {
    let mut rig = Rig::new(None);
    let topics = ["library", "stats", "queue", "downloads"];
    rig.script(ID, "counter", &topics, &topics);
    assert_eq!(rig.mount("a", ID, json!({})), "1-14");
    rig.host.changed("playing");
    assert_eq!(rig.host.deadline(), None);
    rig.engine.set_mono_ms(500);
    for topic in topics {
        rig.host.changed(topic);
    }
    assert_eq!(rig.host.deadline(), Some(516));
    for (now, expected) in [(515, "1-14"), (516, "2-14"), (615, "2-14"), (616, "3-14")] {
        rig.engine.set_mono_ms(now);
        rig.host.run_due();
        assert!(rig.drain().is_empty());
        assert_eq!(rig.text("a"), expected);
        if now == 516 {
            rig.host.changed("queue");
        }
    }
}

#[test]
fn mount_again_is_a_new_size() {
    let mut rig = Rig::new(None);
    rig.script(ID, "counter", &[], &[]);
    let frames = rig.host.frame("a");
    assert_eq!(frames.borrow().revision, 0);
    assert_eq!(rig.mount("a", ID, json!({})), "1-14");
    let first = frames.borrow().revision;
    rig.host
        .mount("a", ID, Size { w: 20.0, h: 9.0 }, json!({}))
        .expect("resize");
    rig.host
        .mount("a", ID, Size { w: 36.0, h: 9.0 }, json!({}))
        .expect("resize again");
    assert!(rig.drain().is_empty());
    assert_eq!(rig.text("a"), "3-36");
    assert_eq!(frames.borrow().revision, first + 1);
}

#[test]
fn last_frame_stays() {
    let mut rig = Rig::new(None);
    rig.script(ID, "counter", &[], &[]);
    rig.mount("a", ID, json!({}));
    rig.host.unmount("a");
    assert_eq!(rig.text("a"), "1-14");
    let preview = manifest("user.sample", &[], json!({"kind":"space"}));
    assert!(rig.host.preview("a", &preview, SIZE, json!({})).is_err());
    assert_eq!(rig.text("a"), "1-14");
    rig.host.forget("a");
    assert_eq!(rig.host.frame("a").borrow().revision, 0);
}

#[test]
fn built_in_and_own_need_no_dialog() {
    let mut rig = Rig::new(None);
    rig.engine.set_library(LibrarySlice {
        tracks: 14,
        ..LibrarySlice::default()
    });
    for (origin, id) in [(WidgetOrigin::Builtin, "tile"), (WidgetOrigin::Own, "user.tile")] {
        let raw = manifest(
            id,
            &["library"],
            json!({"kind":"text","value":"{config.name} {library.tracks} {size.w}"}),
        );
        rig.host.register(&raw, origin, &[], None).expect("register");
        rig.host.mount("a", id, SIZE, json!({"name":"Now"})).expect("mount");
        assert_eq!(rig.text("a"), "Now 14 14");
        assert!(rig.host.widgets().borrow().review.is_none());
    }
}

#[test]
fn installed_shows_a_review() {
    let mut names = TOPICS.to_vec();
    names.extend([
        "do:playback",
        "do:queue",
        "do:library",
        "do:sound",
        "do:app",
        "net:api.example.org",
        "storage",
    ]);
    for permission in grants(&names) {
        let key = permission_key(&permission).expect("review label");
        assert!(
            PERMISSIONS_EN
                .lines()
                .any(|line| line.starts_with(&format!("{key} = ")))
        );
    }
    let mut rig = Rig::new(None);
    let files = FakeFiles::new();
    let mut installer = Installer::new(files.clone(), &dirs(), None);
    let raw = manifest(ID, &["library"], json!({"kind":"text","value":"{library.tracks}"}));
    let rt = FakeRuntime::new();
    rt.block_on(files.write("/data/input/widget.json", raw.to_string().into_bytes()))
        .expect("write");
    let review = rt
        .block_on(installer.review(WidgetSource::Folder("/data/input".into())))
        .expect("review");
    rig.host.show_review(Some(review.clone()));
    assert_eq!(rig.host.widgets().borrow().review.as_ref(), Some(&review));
    assert_eq!(review.wants, grants(&["library"]));
    assert!(rig.host.mount("a", ID, SIZE, json!({})).is_err());
    let info = rt.block_on(installer.install(&review.id, &[])).expect("install");
    rig.host
        .register(&raw, info.origin, &info.grants, None)
        .expect("confirmed");
    rig.host.show_review(None);
    assert_eq!(rig.mount("a", ID, json!({})), "");
}

struct TransportSpy(AtomicUsize);

impl Transport for TransportSpy {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        assert!(matches!(&request.service, Service::Widget(id) if id.0 == ID));
        assert!(request.public_only);
        assert_eq!(request.url.host_str(), Some("api.example.org"));
        assert!(!request.headers.contains("cookie"));
        assert!(!request.headers.contains("cookie2"));
        assert!(!request.headers.contains("host"));
        assert_eq!(request.headers.get("accept"), Some("application/json"));
        let mut headers = Headers::new();
        let mut status = 200;
        match request.url.path() {
            "/large" => headers.insert("content-length", "262145"),
            "/redirect" => {
                status = 302;
                headers.insert("location", "https://elsewhere.example.org/");
            }
            _ => {}
        }
        Box::pin(std::future::ready(Ok(BodyStream::empty(status, request.url, headers))))
    }
}

#[test]
fn net_rules() {
    let spy = Arc::new(TransportSpy(AtomicUsize::new(0)));
    let net = Net::new(
        NetConfig {
            transport: Some(spy.clone()),
            ..NetConfig::default()
        },
        FakeRuntime::new(),
    );
    let mut rig = Rig::new(Some(net.clone()));
    let uses = ["net:api.example.org"];
    let blocks = manifest(ID, &uses, json!({"kind":"space"}));
    assert!(
        rig.host
            .register(&blocks, WidgetOrigin::Installed, &grants(&uses), None)
            .is_err()
    );
    let valid = json!({"url":"https://api.example.org/"});
    rig.script(ID, "get", &uses, &[]);
    assert_eq!(rig.mount("a", ID, valid.clone()), "PermissionDenied");
    rig.host.unmount("a");
    rig.script(ID, "get", &uses, &uses);
    for url in [
        "http://api.example.org/",
        "https://sub.api.example.org/",
        "https://api.example.org.evil.example/",
        "https://other@api.example.org/",
        "https://127.0.0.1/",
    ] {
        assert_eq!(rig.mount("a", ID, json!({"url":url})), "PermissionDenied");
    }
    assert_eq!(spy.0.load(Ordering::Relaxed), 0);
    assert_eq!(rig.mount("a", ID, valid.clone()), "ok");
    assert!(rig.mount("b", ID, valid.clone()).starts_with("RateLimited"));
    rig.engine.set_mono_ms(1000);
    assert_eq!(
        rig.mount("a", ID, json!({"url":"https://api.example.org/large"})),
        "InvalidInput"
    );
    rig.engine.set_mono_ms(2000);
    assert_eq!(
        rig.mount("a", ID, json!({"url":"https://api.example.org/redirect"})),
        "PermissionDenied"
    );
    rig.engine.set_mono_ms(3000);
    net.set_offline_only(true);
    assert_eq!(rig.mount("a", ID, valid), "PermissionDenied");
    assert_eq!(spy.0.load(Ordering::Relaxed), 3);
}

#[test]
fn storage_is_separate_and_small() {
    let mut rig = Rig::new(None);
    let other = "dev.example.other";
    for id in [ID, other] {
        rig.script(id, "storage", &["storage"], &["storage"]);
    }
    assert_eq!(rig.mount("a", ID, json!({"write":1024})), "ok");
    assert_eq!(rig.mount("b", other, json!({})), "empty");
    assert_eq!(rig.mount("c", ID, json!({"write":65537})), "StorageFull");
    assert_eq!(rig.mount("c", ID, json!({})), "1024");
    rig.script(ID, "storage", &["storage"], &[]);
    assert!(rig.drain().is_empty());
    assert_eq!(rig.text("c"), "PermissionDenied");
    assert_eq!(rig.mount("a", ID, json!({"write":20})), "PermissionDenied");
}

fn suspend() -> Rig {
    let mut rig = Rig::new(None);
    rig.script(ID, "kill", &[], &[]);
    assert_eq!(rig.mount("a", ID, json!({})), "1-14");
    for (index, t) in [0, 60_001, 60_002, 60_003].into_iter().enumerate() {
        rig.engine.set_mono_ms(t);
        assert_eq!(rig.mount("a", ID, json!({"kill":true})), "1-14");
        if index < 3 {
            assert_eq!(rig.host.widgets().borrow().installed[0].state, WidgetState::Ready);
        }
    }
    rig
}

#[test]
fn three_strikes_suspend() {
    let mut rig = suspend();
    assert!(
        matches!(&rig.host.widgets().borrow().installed[0].state, WidgetState::Suspended { reason } if !reason.is_empty())
    );
    assert!(!rig.host.widgets().borrow().problems["a"].is_empty());
    assert!(rig.host.press("a", "go").is_empty());
    assert!(rig.drain().is_empty());
}

#[test]
fn restart_works() {
    let mut rig = suspend();
    rig.host
        .mount("a", ID, Size { w: 22.0, h: 9.0 }, json!({}))
        .expect("resize");
    assert_eq!(rig.text("a"), "1-14");
    rig.host.restart(ID);
    assert!(rig.drain().is_empty());
    assert_eq!(rig.text("a"), "1-22");
    assert_eq!(rig.host.widgets().borrow().installed[0].state, WidgetState::Ready);
}

#[test]
fn no_source_addresses() {
    let mut rig = Rig::new(None);
    rig.engine.set_sources(SourcesSlice {
        sources: vec![SourceStatus {
            config: SourceConfig {
                id: SourceId(1),
                name: "Studio".into(),
                kind: SourceKind::Local,
                enabled: true,
                priority: 0,
                base_url: Some("https://private.example.org/".into()),
                username: Some("guest-user".into()),
                options: json!({"path":"/private/music"}),
            },
            state: SourceState::Failed {
                error: CoreError::new(ErrorCode::Offline, "private.example.org"),
            },
            tracks: 12,
            last_sync_at: None,
            capabilities: Capabilities::all(),
        }],
        ..Default::default()
    });
    rig.script(ID, "sources", &TOPICS, &TOPICS);
    let text = rig.mount("a", ID, json!({}));
    assert!(text.contains("Studio"));
    for secret in ["private.example.org", "guest-user", "/private/music"] {
        assert!(!text.contains(secret));
    }
}

#[test]
fn preview_never_acts() {
    let mut rig = Rig::new(None);
    let raw = manifest(
        "user.example",
        &["library", "do:playback"],
        json!({"kind":"text","value":"{library.tracks}","press":"playback.toggle"}),
    );
    rig.host.preview("p", &raw, SIZE, json!({})).expect("preview");
    assert_eq!(rig.text("p"), "0");
    assert!(rig.host.press("p", "playback.toggle").is_empty());
    assert_eq!(rig.host.try_it("p", "playback.toggle").len(), 1);
    assert!(rig.host.widgets().borrow().installed.is_empty());
    rig.host.unmount("p");
    assert_eq!(rig.host.frame("p").borrow().revision, 0);
}

#[test]
fn named_list_uses_the_displayed_tracks() {
    let mut rig = Rig::new(None);
    rig.engine.answer(
        Query::Bookmarks { track: None },
        QueryResult::Bookmarks(vec![Bookmark {
            id: BookmarkId(8),
            track: TrackId(42),
            start_ms: 0,
            end_ms: None,
            label: "Here".into(),
            note: String::new(),
            created_at: 1,
        }]),
    );
    let mut raw = manifest(
        "list",
        &["library", "do:queue"],
        json!({
            "kind":"text","value":"{marks.0.title}","press":{"name":"queue.play","args":{"list":"marks"}}
        }),
    );
    raw["data"] = json!({"marks":{"from":"bookmarks","limit":"{config.rows}"}});
    rig.host
        .register(&raw, WidgetOrigin::Builtin, &[], None)
        .expect("register");
    rig.host.mount("a", "list", SIZE, json!({"rows":1})).expect("mount");
    assert!(rig.drain().is_empty());
    let before = rig.host.frame("a").borrow().root.common.press.clone().expect("press");
    assert!(rig.host.press("a", &before).is_empty());
    rig.engine.set_mono_ms(100);
    rig.host.run_due();
    assert_eq!(rig.text("a"), "Here");
    let press = rig.host.frame("a").borrow().root.common.press.clone().expect("press");
    assert!(matches!(rig.host.press("a", &press).as_slice(),
        [Resolved::Intent(Intent::Queue(QueueIntent::Play { what: PlayTarget::Tracks(ids), .. }))] if ids.as_slice() == [TrackId(42)]));
}

#[test]
fn scripts_are_optional_and_mounts_are_bounded() {
    let source = Arc::new(Source(FakeEngine::new()));
    let mut host = WidgetHost::new(source, None, Storage::new(FakeFiles::new(), dirs()));
    host.register(&manifest(ID, &[], Value::Null), WidgetOrigin::Installed, &[], None)
        .expect("register");
    for i in 0..12 {
        host.mount(&i.to_string(), ID, SIZE, json!({})).expect("script");
    }
    assert!(matches!(&host.frame("0").borrow().root.block,
        Block::Text { value: TextValue::Fixed(text), .. } if text == "scripts are not available yet"));
    assert!(host.mount("extra", ID, SIZE, json!({})).is_err());
    let raw = manifest("tile", &[], json!({"kind":"space"}));
    host.register(&raw, WidgetOrigin::Builtin, &[], None).expect("blocks");
    for i in 12..60 {
        host.mount(&i.to_string(), "tile", SIZE, json!({})).expect("blocks");
    }
    assert!(host.mount("extra", "tile", SIZE, json!({})).is_err());
    host.unmount("0");
    host.mount("extra", "tile", SIZE, json!({})).expect("vacant");
}

#[test]
fn refresh_intervals_and_resize_bursts() {
    for (refresh, period) in [("second", 1000), ("minute", 60_000)] {
        let mut rig = Rig::new(None);
        let mut raw = manifest(ID, &[], Value::Null);
        raw["refresh"] = json!(refresh);
        rig.host
            .register(&raw, WidgetOrigin::Installed, &[], Some("counter".into()))
            .expect("script");
        rig.mount("a", ID, json!({}));
        assert_eq!(rig.host.deadline(), Some(period));
        rig.engine.set_mono_ms(period);
        rig.host.run_due();
        assert!(rig.drain().is_empty());
        assert_eq!(rig.text("a"), "2-14");
        assert_eq!(rig.host.deadline(), Some(period * 2));
        rig.host.unmount("a");
        assert_eq!(rig.host.deadline(), None);
    }
    let mut rig = Rig::new(None);
    rig.script(ID, "counter", &[], &[]);
    for w in 1..=15 {
        rig.host
            .mount("a", ID, Size { w: w as f32, h: 12.0 }, json!({}))
            .expect("mount");
        assert!(rig.drain().is_empty());
    }
    assert_eq!(rig.text("a"), "10-10");
    rig.engine.set_mono_ms(1000);
    rig.host.run_due();
    assert!(rig.drain().is_empty());
    assert_eq!(rig.text("a"), "11-15");
}

#[test]
fn revocation_cancels_pending_presses_and_clears_retained_frames() {
    let mut rig = Rig::new(None);
    rig.script(ID, "actions", &["do:playback"], &["do:playback"]);
    rig.mount("a", ID, json!({}));
    rig.mount("b", ID, json!({}));
    rig.host.unmount("b");
    assert!(rig.host.press("a", "go").is_empty());
    assert!(rig.host.busy());
    rig.script(ID, "actions", &["do:playback"], &[]);
    assert!(rig.drain().is_empty());
    assert!(matches!(rig.host.frame("b").borrow().root.block, Block::Space));
}

#[test]
fn only_the_engine_can_supply_a_picture_path() {
    let mut rig = Rig::new(None);
    rig.script(ID, "picture", &[], &[]);
    rig.host.mount("a", ID, SIZE, json!({})).expect("mount");
    assert!(rig.drain().is_empty());
    assert!(matches!(
        &rig.host.frame("a").borrow().root.block,
        Block::Picture {
            art: ArtState::Loading { .. },
            ..
        }
    ));
    assert_eq!(rig.host.pictures("a").count(), 0);
    let raw = manifest("picture", &[], json!({"kind":"picture","art":"mark.png"}));
    rig.host
        .register(&raw, WidgetOrigin::Builtin, &[], None)
        .expect("register");
    rig.host.mount("a", "picture", SIZE, json!({})).expect("blocks");
    assert_eq!(rig.host.pictures("a").collect::<Vec<_>>(), ["mark.png"]);
    rig.host.picture(
        "a",
        "mark.png".into(),
        ArtState::Ready {
            path: "approved".into(),
            width: 5,
            height: 6,
            moving: false,
            page: None,
        },
    );
    rig.engine.set_mono_ms(100);
    rig.host.run_due();
    assert!(matches!(&rig.host.frame("a").borrow().root.block,
        Block::Picture { art: ArtState::Ready { path, .. }, .. } if path == "approved"));
}

#[test]
fn live_values_and_direct_controls_need_grants() {
    let mut rig = Rig::new(None);
    let raw = manifest(
        ID,
        &["playing", "do:queue"],
        json!({
            "kind":"column", "children":[{"kind":"text","value":"{live.position}"},{"kind":"toggle","of":"shuffle"}]
        }),
    );
    rig.host
        .register(&raw, WidgetOrigin::Installed, &[], None)
        .expect("register");
    rig.host.mount("a", ID, SIZE, json!({})).expect("mount");
    let frames = rig.host.frame("a");
    let first = frames.borrow().clone();
    let Block::Column { children, .. } = &first.root.block else {
        panic!("column")
    };
    assert!(matches!(&children[0].block, Block::Text { value: TextValue::Fixed(value), .. } if value.is_empty()));
    assert!(matches!(children[1].block, Block::Space));
    rig.host
        .register(&raw, WidgetOrigin::Installed, &grants(&["playing", "do:queue"]), None)
        .expect("grant");
    let second = frames.borrow().clone();
    let Block::Column { children, .. } = &second.root.block else {
        panic!("column")
    };
    assert!(matches!(
        &children[0].block,
        Block::Text {
            value: TextValue::Live(_),
            ..
        }
    ));
    assert!(matches!(children[1].block, Block::Toggle { .. }));
}

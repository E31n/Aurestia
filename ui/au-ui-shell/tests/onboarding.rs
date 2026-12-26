//! First start (Onboarding) and source manager (Sources), driven with fake and scripted engines.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use au_contracts::audio::PcmTap;
use au_contracts::engine::{
    EngineApi, Intent, Notice, Query, QueryResult, Slices, SourceIntent, SourceState, SourceStatus, SourcesSlice,
    UiRequest,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::nav::{Route, RouteKind};
use au_contracts::platform::Secret;
use au_contracts::provider::{Capabilities, Health, SourceConfig, SourceKind};
use au_contracts::rt::BoxFut;
use au_contracts::theme::ThemeMode;
use au_contracts::widget::WidgetFrame;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, draw, theme};
use au_ui_kit::{Nav, Registry, Tokens, UiCx, set_theme, t};
use gpui_kit::component::Root;
use gpui_kit::test::{ElementSnapshot, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Context, ElementId, IntoElement, Render, TestAppContext, VisualTestContext, Window, px, size,
};
use serde_json::{Value, json};
use tokio::sync::{oneshot, watch};

const SECRET_PASSWORD: &str = "s3cr3t-p4ssw0rd-999";

type QueryHandler = Box<dyn FnMut(&Query) -> BoxFut<'static, Result<QueryResult, CoreError>> + Send>;

struct ScriptedEngine {
    inner: Arc<FakeEngine>,
    asked: Mutex<Vec<Query>>,
    on_query: Mutex<QueryHandler>,
}

impl ScriptedEngine {
    fn new(
        on_query: impl FnMut(&Query) -> BoxFut<'static, Result<QueryResult, CoreError>> + Send + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            inner: FakeEngine::new(),
            asked: Mutex::new(Vec::new()),
            on_query: Mutex::new(Box::new(on_query)),
        })
    }

    fn with_health(health: Health) -> Arc<Self> {
        Self::new(move |query| match query {
            Query::TestSource { .. } => {
                let h = health.clone();
                Box::pin(async move { Ok(QueryResult::SourceHealth(h)) })
            }
            _ => Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "unexpected query")) }),
        })
    }

    fn set_handler(
        &self,
        on_query: impl FnMut(&Query) -> BoxFut<'static, Result<QueryResult, CoreError>> + Send + 'static,
    ) {
        *self.on_query.lock().expect("lock handler") = Box::new(on_query);
    }

    fn asked(&self) -> Vec<Query> {
        self.asked.lock().expect("lock asked").clone()
    }

    fn intents(&self) -> Vec<Intent> {
        self.inner.intents()
    }
}

impl EngineApi for ScriptedEngine {
    fn dispatch(&self, intent: Intent) {
        self.inner.dispatch(intent);
    }

    fn next_seek_sequence(&self) -> u64 {
        self.inner.next_seek_sequence()
    }

    fn slices(&self) -> &Slices {
        self.inner.slices()
    }

    fn frame(&self, instance: &str) -> watch::Receiver<Arc<WidgetFrame>> {
        self.inner.frame(instance)
    }

    fn query(&self, query: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        self.asked.lock().expect("lock asked").push(query.clone());
        (self.on_query.lock().expect("lock handler"))(&query)
    }

    fn next_notice(&self) -> BoxFut<'static, Notice> {
        self.inner.next_notice()
    }

    fn next_request(&self) -> BoxFut<'static, UiRequest> {
        self.inner.next_request()
    }

    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        self.inner.tap()
    }

    fn mono_ms(&self) -> u64 {
        self.inner.mono_ms()
    }
}

fn route(kind: RouteKind) -> Route {
    Route {
        kind,
        id: None,
        text: None,
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn open(cx: &mut TestAppContext, engine: Arc<dyn EngineApi>, first: RouteKind) -> (Nav, &mut VisualTestContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let (ui, nav) = cx.update(|cx| {
        let nav = Nav::new(route(first), cx);
        let ui = UiCx {
            engine,
            nav: nav.clone(),
        };
        ui.share(cx);
        (ui, nav)
    });
    let open_ui = ui.clone();
    let (_, vcx) = cx.add_window_view(move |window, cx| {
        let mut registry = Registry::default();
        au_ui_shell::register(&mut registry);
        registry.install(cx);
        let view = Registry::open(route(first), &open_ui, window, cx);
        Root::new(view, window, cx)
    });
    vcx.simulate_resize(DESKTOP);
    frame(vcx);
    (nav, vcx)
}

fn tree_nodes(cx: &mut VisualTestContext) -> Vec<Value> {
    cx.simulate_accessibility_activation();
    frame(cx);
    let json = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility gives a tree");
    let tree: Value = serde_json::from_str(&json).expect("the tree is JSON");
    tree["nodes"]
        .as_object()
        .expect("it has nodes")
        .values()
        .cloned()
        .collect()
}

fn labelled(nodes: &[Value], expected: impl AsRef<str>) -> bool {
    let expected = expected.as_ref();
    nodes
        .iter()
        .any(|node| node["aria"]["role"].as_str() == Some("Label") && node["aria"]["value"].as_str() == Some(expected))
}

fn has_text_containing(nodes: &[Value], needle: &str) -> bool {
    nodes.iter().any(|node| {
        node["aria"]["value"]
            .as_str()
            .is_some_and(|value| value.contains(needle))
            || node["aria"]["label"]
                .as_str()
                .is_some_and(|label| label.contains(needle))
    })
}

fn element(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<ElementSnapshot> {
    cx.update(|window, _| window.try_find(id))
}

fn click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    cx.update(|window, cx| window.click(id, cx));
    frame(cx);
}

fn press(cx: &mut VisualTestContext, key: &str) {
    cx.update(|window, cx| window.press(key, cx));
    frame(cx);
}

fn type_into(cx: &mut VisualTestContext, id: impl Into<ElementId>, text: &str) {
    click(cx, id);
    cx.simulate_input(text);
    frame(cx);
}

fn sample_health(name: &str, caps: Capabilities) -> Health {
    Health {
        latency_ms: 18,
        server_name: name.to_owned(),
        server_version: Some("0.55.0".to_owned()),
        capabilities: caps,
        warning: None,
    }
}

fn test_source_queries(engine: &ScriptedEngine) -> Vec<(SourceConfig, Option<Secret>)> {
    engine
        .asked()
        .into_iter()
        .filter_map(|query| match query {
            Query::TestSource { config, secret } => Some((config, secret)),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
fn three_ways(cx: &mut TestAppContext) {
    // 1. Local only
    {
        let engine = ScriptedEngine::with_health(sample_health("Local", Capabilities::INDEXABLE));
        let (nav, cx) = open(cx, engine.clone(), RouteKind::Onboarding);
        click(cx, "onboarding-way-local");
        click(cx, "source-pick-folders");
        cx.simulate_path_prompt_response(|options| {
            assert!(options.directories && !options.files && options.multiple);
            Some(vec![PathBuf::from("D:/Music")])
        });
        frame(cx);
        click(cx, "source-form-submit");

        let added = engine.intents();
        assert_eq!(added.len(), 1);
        match &added[0] {
            Intent::Source(SourceIntent::Add { config, secret }) => {
                assert_eq!(config.kind, SourceKind::Local);
                assert!(secret.is_none());
                assert_eq!(
                    config.options,
                    json!({ "roots": [{ "id": "root", "path": "D:/Music" }] })
                );
            }
            other => panic!("expected SourceIntent::Add, got {other:?}"),
        }

        click(cx, "onboarding-finish");
        let current = cx.update(|_, cx| nav.current(cx));
        assert_eq!(current.kind, RouteKind::Home);
    }

    // 2. Server only (Navidrome / Subsonic, without http:// and with trailing slash)
    {
        let engine = ScriptedEngine::with_health(sample_health(
            "My Navidrome",
            Capabilities::INDEXABLE | Capabilities::LYRICS,
        ));
        let (nav, cx) = open(cx, engine.clone(), RouteKind::Onboarding);
        click(cx, "onboarding-way-server");
        type_into(cx, "source-address", "music.example.com/");
        type_into(cx, "source-username", "alice");
        type_into(cx, "source-password", "pw-123");

        cx.executor().advance_clock(Duration::from_millis(600));
        frame(cx);
        assert!(
            test_source_queries(&engine).is_empty(),
            "typing must not send credentials"
        );
        click(cx, "source-test");
        let probes = test_source_queries(&engine);
        assert_eq!(probes.len(), 1);
        assert_eq!(probes[0].0.base_url.as_deref(), Some("https://music.example.com"));
        assert_eq!(probes[0].0.kind, SourceKind::Subsonic);

        click(cx, "source-form-submit");
        assert_eq!(test_source_queries(&engine).len(), 2, "tests once more on Add");
        let added = engine.intents();
        assert_eq!(added.len(), 1);
        match &added[0] {
            Intent::Source(SourceIntent::Add { config, secret }) => {
                assert_eq!(config.kind, SourceKind::Subsonic);
                assert_eq!(config.base_url.as_deref(), Some("https://music.example.com"));
                assert_eq!(config.username.as_deref(), Some("alice"));
                assert_eq!(config.name, "My Navidrome");
                assert_eq!(secret.as_ref().map(Secret::expose), Some("pw-123"));
            }
            other => panic!("expected SourceIntent::Add, got {other:?}"),
        }

        click(cx, "onboarding-finish");
        let current = cx.update(|_, cx| nav.current(cx));
        assert_eq!(current.kind, RouteKind::Home);
    }

    // 3. Both (local first, then Jellyfin server)
    {
        let engine = ScriptedEngine::with_health(sample_health("Living Room Jellyfin", Capabilities::INDEXABLE));
        let (nav, cx) = open(cx, engine.clone(), RouteKind::Onboarding);
        click(cx, "onboarding-way-both");
        click(cx, "source-pick-folders");
        cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from("D:/Flac")]));
        frame(cx);
        click(cx, "source-form-submit");

        // Now on server step 2 of 2
        click(cx, "onboarding-kind-jellyfin");
        type_into(cx, "source-address", "https://jelly.example.test/");
        type_into(cx, "source-username", "bob");
        type_into(cx, "source-password", "pw-456");
        click(cx, "source-form-submit");

        let intents = engine.intents();
        assert_eq!(intents.len(), 2);
        assert!(matches!(
            &intents[0],
            Intent::Source(SourceIntent::Add { config, .. }) if config.kind == SourceKind::Local
        ));
        assert!(matches!(
            &intents[1],
            Intent::Source(SourceIntent::Add { config, .. }) if config.kind == SourceKind::Jellyfin
        ));

        click(cx, "onboarding-finish");
        let current = cx.update(|_, cx| nav.current(cx));
        assert_eq!(current.kind, RouteKind::Home);
    }
}

#[gpui_kit::test]
fn connection_problems_are_named(cx: &mut TestAppContext) {
    let cases = [
        (
            ErrorCode::Offline,
            t!("sources.error-offline"),
            t!("sources.error-offline-next"),
        ),
        (
            ErrorCode::Timeout,
            t!("sources.error-timeout"),
            t!("sources.error-timeout-next"),
        ),
        (
            ErrorCode::Unauthorized,
            t!("sources.error-unauthorized"),
            t!("sources.error-unauthorized-next"),
        ),
        (
            ErrorCode::PermissionDenied,
            t!("sources.error-permission-denied"),
            t!("sources.error-permission-denied-next"),
        ),
        (
            ErrorCode::NotFound,
            t!("sources.error-not-found"),
            t!("sources.error-not-found-next"),
        ),
        (
            ErrorCode::Unsupported,
            t!("sources.error-unsupported"),
            t!("sources.error-unsupported-next"),
        ),
        (
            ErrorCode::RateLimited { retry_after_ms: None },
            t!("sources.error-rate-limited"),
            t!("sources.error-rate-limited-next"),
        ),
        (
            ErrorCode::RateLimited {
                retry_after_ms: Some(5000),
            },
            t!("sources.error-rate-limited"),
            t!("sources.error-rate-limited-wait", seconds = 5u64),
        ),
        (
            ErrorCode::Conflict,
            t!("sources.error-conflict"),
            t!("sources.error-conflict-next"),
        ),
        (
            ErrorCode::InvalidInput,
            t!("sources.error-invalid-input"),
            t!("sources.error-invalid-input-next"),
        ),
        (
            ErrorCode::MediaUnplayable,
            t!("sources.error-media-unplayable"),
            t!("sources.error-media-unplayable-next"),
        ),
        (
            ErrorCode::DeviceUnavailable,
            t!("sources.error-device-unavailable"),
            t!("sources.error-device-unavailable-next"),
        ),
        (
            ErrorCode::StorageFull,
            t!("sources.error-storage-full"),
            t!("sources.error-storage-full-next"),
        ),
        (
            ErrorCode::Corrupt,
            t!("sources.error-corrupt"),
            t!("sources.error-corrupt-next"),
        ),
        (
            ErrorCode::Internal,
            t!("sources.error-internal"),
            t!("sources.error-internal-next"),
        ),
        (
            ErrorCode::BlockedByBrowser,
            t!("sources.error-blocked-by-browser"),
            t!("sources.error-blocked-by-browser-next"),
        ),
        (
            ErrorCode::Certificate {
                sha256: "AA:BB:CC:11:22:33".to_owned(),
            },
            t!("sources.error-certificate"),
            t!("sources.error-certificate-next"),
        ),
    ];

    let engine = ScriptedEngine::new(|_| Box::pin(async { Err(CoreError::new(ErrorCode::Offline, "down")) }));
    let (_, cx) = open(cx, engine.clone(), RouteKind::Onboarding);
    click(cx, "onboarding-way-server");
    type_into(cx, "source-address", "https://server.example.test");

    let mut seen_messages = BTreeSet::new();
    let mut seen_next_steps = BTreeSet::new();

    for (code, expected_msg, expected_next) in cases {
        let returned = code.clone();
        engine.set_handler(move |_| {
            let err = CoreError::new(returned.clone(), "raw diagnostic");
            Box::pin(async move { Err(err) })
        });
        cx.executor().advance_clock(Duration::from_millis(600));
        frame(cx);
        if element(cx, "source-test-again").is_some() {
            click(cx, "source-test-again");
        } else {
            click(cx, "source-form-submit");
        }
        let nodes = tree_nodes(cx);
        assert!(labelled(&nodes, expected_msg.clone()), "shows message for {code:?}");
        assert!(labelled(&nodes, expected_next.clone()), "shows next step for {code:?}");
        if !matches!(
            code,
            ErrorCode::RateLimited {
                retry_after_ms: Some(_)
            }
        ) {
            assert!(
                seen_messages.insert(expected_msg.to_string()),
                "message for {code:?} must be unique"
            );
        }
        assert!(
            seen_next_steps.insert(expected_next.to_string()),
            "next step for {code:?} must be unique"
        );

        if let ErrorCode::Certificate { sha256 } = &code {
            assert!(labelled(&nodes, sha256), "shows certificate fingerprint");
            assert!(element(cx, "source-trust-cert").is_some(), "shows Trust it button");
            let expected_pin = sha256.clone();
            engine.set_handler(move |query| match query {
                Query::TestSource { config, .. }
                    if config.options["certificateSha256"].as_str() == Some(expected_pin.as_str()) =>
                {
                    let h = sample_health("Self-Signed Server", Capabilities::INDEXABLE);
                    Box::pin(async move { Ok(QueryResult::SourceHealth(h)) })
                }
                _ => {
                    let err = CoreError::new(
                        ErrorCode::Certificate {
                            sha256: expected_pin.clone(),
                        },
                        "untrusted",
                    );
                    Box::pin(async move { Err(err) })
                }
            });
            click(cx, "source-trust-cert");
            let after_trust = tree_nodes(cx);
            assert!(
                labelled(&after_trust, t!("sources.cert-trusted")),
                "trusting certificate re-tests and succeeds"
            );
        }
    }

    // Cancelled must not show any error box.
    engine.set_handler(|_| Box::pin(async { Err(CoreError::new(ErrorCode::Cancelled, "cancelled")) }));
    click(cx, "source-form-submit");
    let after_cancel = tree_nodes(cx);
    assert!(!has_text_containing(&after_cancel, "cancelled"));
}

#[gpui_kit::test]
fn password_field_is_not_in_any_slice_or_picture(cx: &mut TestAppContext) {
    let engine = ScriptedEngine::with_health(sample_health("Secure Server", Capabilities::INDEXABLE));
    let (_, cx) = open(cx, engine.clone(), RouteKind::Onboarding);
    click(cx, "onboarding-way-server");
    type_into(cx, "source-address", "https://secure.example.test");
    type_into(cx, "source-username", "dana");
    type_into(cx, "source-password", SECRET_PASSWORD);

    let nodes = tree_nodes(cx);
    let a11y = format!("{nodes:?}");
    assert!(
        !a11y.contains(SECRET_PASSWORD),
        "password must never appear in the accessibility tree"
    );

    cx.executor().advance_clock(Duration::from_millis(600));
    frame(cx);
    click(cx, "source-form-submit");

    // Check every slice Debug output.
    let slices = engine.slices();
    let all_slices = format!(
        "{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}",
        *slices.playback.borrow(),
        *slices.queue.borrow(),
        *slices.library.borrow(),
        *slices.sources.borrow(),
        *slices.lyrics.borrow(),
        *slices.theme.borrow(),
        *slices.home.borrow(),
        *slices.widgets.borrow(),
        *slices.downloads.borrow(),
        *slices.settings.borrow(),
        *slices.connect.borrow(),
        *slices.sound.borrow(),
        *slices.system.borrow(),
    );
    assert!(
        !all_slices.contains(SECRET_PASSWORD),
        "password must never reach any slice"
    );

    // Check Debug output of every intent and query.
    let intents_debug = format!("{:?}", engine.intents());
    let queries_debug = format!("{:?}", engine.asked());
    assert!(!intents_debug.contains(SECRET_PASSWORD), "password redacted in intents");
    assert!(!queries_debug.contains(SECRET_PASSWORD), "password redacted in queries");

    // Confirm rendering with a masked password input succeeds in the headless wgpu renderer.
    let image = draw(DESKTOP, ThemeMode::Dark, |window, cx| {
        let engine = ScriptedEngine::with_health(sample_health("Secure Server", Capabilities::INDEXABLE));
        let ui = UiCx {
            engine,
            nav: Nav::new(route(RouteKind::Onboarding), cx),
        };
        ui.share(cx);
        let mut registry = Registry::default();
        au_ui_shell::register(&mut registry);
        registry.install(cx);
        Registry::open(route(RouteKind::Onboarding), &ui, window, cx)
    })
    .expect("headless draw succeeds");
    assert!(image.width() > 0 && image.height() > 0);
}

#[gpui_kit::test]
fn toggle_and_reorder_sources(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_sources(SourcesSlice {
        sources: vec![
            SourceStatus {
                config: SourceConfig {
                    id: SourceId(1),
                    kind: SourceKind::Local,
                    name: "My Folders".into(),
                    enabled: true,
                    priority: 10,
                    base_url: None,
                    username: None,
                    options: json!({
                        "roots": [
                            { "id": "root", "path": "D:/Music" },
                            { "id": "root-2", "path": "E:/Vinyl" }
                        ]
                    }),
                },
                state: SourceState::Syncing {
                    done: 120,
                    total: Some(900),
                },
                tracks: 900,
                last_sync_at: Some(1_760_000_000_000),
                capabilities: Capabilities::INDEXABLE | Capabilities::CHANGE_FEED,
            },
            SourceStatus {
                config: SourceConfig {
                    id: SourceId(2),
                    kind: SourceKind::Subsonic,
                    name: "Home Navidrome".into(),
                    enabled: true,
                    priority: 5,
                    base_url: Some("https://navidrome.example.test".into()),
                    username: Some("alice".into()),
                    options: json!({}),
                },
                state: SourceState::Idle,
                tracks: 42,
                last_sync_at: None,
                capabilities: Capabilities::INDEXABLE | Capabilities::LYRICS,
            },
            SourceStatus {
                config: SourceConfig {
                    id: SourceId(3),
                    kind: SourceKind::Jellyfin,
                    name: "Public Jellyfin".into(),
                    enabled: true,
                    priority: 2,
                    base_url: Some("http://jellyfin.example.com".into()),
                    username: None,
                    options: json!({}),
                },
                state: SourceState::NeedsLogin,
                tracks: 1,
                last_sync_at: None,
                capabilities: Capabilities::INDEXABLE,
            },
            SourceStatus {
                config: SourceConfig {
                    id: SourceId(4),
                    kind: SourceKind::HttpPlugin,
                    name: "Stream Plugin".into(),
                    enabled: true,
                    priority: 1,
                    base_url: Some("https://plugin.example.test".into()),
                    username: None,
                    options: json!({}),
                },
                state: SourceState::Offline,
                tracks: 0,
                last_sync_at: None,
                capabilities: Capabilities::LIVE_SEARCH | Capabilities::LYRICS,
            },
            SourceStatus {
                config: SourceConfig {
                    id: SourceId(5),
                    kind: SourceKind::Local,
                    name: "ignored".into(),
                    enabled: true,
                    priority: 0,
                    base_url: None,
                    username: None,
                    options: json!({
                        "opened": true,
                        "roots": [{ "id": "root", "path": "C:/Downloads/Singles" }]
                    }),
                },
                state: SourceState::Idle,
                tracks: 3,
                last_sync_at: None,
                capabilities: Capabilities::empty(),
            },
        ],
        ..Default::default()
    });

    let (_, cx) = open(cx, engine.clone(), RouteKind::Sources);
    // Tall enough for all five cards.
    cx.simulate_resize(size(px(1280.0), px(1600.0)));
    frame(cx);
    let collapsed = tree_nodes(cx);
    assert!(labelled(&collapsed, "My Folders"));
    assert!(labelled(&collapsed, t!("sources.state-needs-login")));
    assert!(element(cx, "source-fix-3").is_some());
    assert!(element(cx, "source-fix-4").is_some());
    assert!(!labelled(&collapsed, "D:/Music"));
    assert!(!labelled(&collapsed, "https://navidrome.example.test"));
    for id in 1..=5 {
        click(cx, format!("source-details-{id}"));
    }
    let nodes = tree_nodes(cx);
    for expected in [
        "My Folders",
        "D:/Music",
        "E:/Vinyl",
        "Home Navidrome",
        "https://navidrome.example.test",
        "Public Jellyfin",
        "http://jellyfin.example.com",
        "Stream Plugin",
        "C:/Downloads/Singles",
    ] {
        assert!(labelled(&nodes, expected), "source field {expected:?} is visible");
    }
    assert!(labelled(&nodes, t!("sources.opened-files")));
    assert!(labelled(
        &nodes,
        t!("sources.state-syncing-progress", done = 120u32, total = 900u32)
    ));
    assert!(labelled(&nodes, t!("sources.state-idle")));
    assert!(labelled(&nodes, t!("sources.state-needs-login")));
    assert!(labelled(&nodes, t!("sources.state-offline")));
    assert!(labelled(&nodes, t!("sources.insecure")));
    assert!(labelled(&nodes, t!("sources.cap-live-search")));
    assert!(labelled(&nodes, t!("sources.cap-lyrics")));
    assert!(
        element(cx, "source-5-add-folder").is_none(),
        "Opened files must not offer Add folder"
    );

    // Toggle source 2 off.
    click(cx, "source-toggle-2");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Source(SourceIntent::SetEnabled {
            id: SourceId(2),
            on: false,
        }))
    );

    // Reorder source 2 up via its dropdown menu:
    // Scan again (0), Full scan (1), Edit (2), Move up (3).
    click(cx, "source-menu-2");
    for _ in 0..4 {
        press(cx, "down");
    }
    press(cx, "enter");
    let intents = engine.intents();
    assert!(
        intents.iter().any(|intent| matches!(
            intent,
            Intent::Source(SourceIntent::SetPriority {
                id: SourceId(2),
                priority: 10
            })
        )),
        "expected SetPriority moving source 2 up, got {intents:?}"
    );

    // Remove confirmation for Opened files (menu: Move up (0), separator, Remove (2)).
    click(cx, "source-menu-5");
    let menu_nodes = tree_nodes(cx);
    assert!(!has_text_containing(&menu_nodes, &t!("sources.menu-rescan")));
    assert!(!has_text_containing(&menu_nodes, &t!("sources.menu-edit")));
    press(cx, "down");
    press(cx, "down");
    press(cx, "enter");
    let confirm_nodes = tree_nodes(cx);
    assert!(labelled(&confirm_nodes, t!("sources.remove-help")));

    let before_cancel = engine.intents().len();
    click(cx, "sources-remove-cancel");
    assert_eq!(engine.intents().len(), before_cancel, "cancel must not remove");

    click(cx, "source-menu-5");
    press(cx, "down");
    press(cx, "down");
    press(cx, "enter");
    click(cx, "sources-remove-confirm-btn");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Source(SourceIntent::Remove { id: SourceId(5) }))
    );
}

#[gpui_kit::test]
fn plugin_address(cx: &mut TestAppContext) {
    let plugin_caps = Capabilities::LIVE_SEARCH | Capabilities::LYRICS | Capabilities::WORD_LYRICS;
    let engine = ScriptedEngine::with_health(sample_health("Example Streamer", plugin_caps));
    let (_, cx) = open(cx, engine.clone(), RouteKind::Sources);
    click(cx, "sources-add-button");
    click(cx, "sources-add-plugin");
    type_into(cx, "source-address", "https://plugin.example.test/api/");

    cx.executor().advance_clock(Duration::from_millis(400));
    frame(cx);
    assert!(
        test_source_queries(&engine).is_empty(),
        "probe waits for 600 ms of quiet before running"
    );

    cx.executor().advance_clock(Duration::from_millis(250));
    frame(cx);
    assert_eq!(test_source_queries(&engine).len(), 1);
    let nodes = tree_nodes(cx);
    assert!(has_text_containing(&nodes, "Example Streamer"));
    assert!(labelled(&nodes, t!("sources.cap-live-search")));
    assert!(labelled(&nodes, t!("sources.cap-lyrics")));
    assert!(labelled(&nodes, t!("sources.cap-word-lyrics")));

    click(cx, "source-form-submit");
    assert_eq!(test_source_queries(&engine).len(), 2, "tests once more on Add");
    match engine.intents().last() {
        Some(Intent::Source(SourceIntent::Add { config, .. })) => {
            assert_eq!(config.kind, SourceKind::HttpPlugin);
            assert_eq!(config.name, "Example Streamer");
            assert_eq!(config.base_url.as_deref(), Some("https://plugin.example.test/api"));
        }
        other => panic!("expected SourceIntent::Add for plugin, got {other:?}"),
    }
}

#[gpui_kit::test]
fn web_local_explains_browser_limits(cx: &mut TestAppContext) {
    struct WebNoticeHost(Arc<AtomicBool>);
    impl Render for WebNoticeHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = *Tokens::get(cx);
            let switched = self.0.clone();
            au_ui_shell::sources::web_local_notice(
                tokens,
                Some(Box::new(move |_, _, _| {
                    switched.store(true, Ordering::SeqCst);
                })),
            )
        }
    }

    let switched = Arc::new(AtomicBool::new(false));
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let flag = switched.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|_| WebNoticeHost(flag));
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(420.0), px(800.0)));
    frame(cx);

    let nodes = tree_nodes(cx);
    assert!(labelled(&nodes, t!("sources.web-local-title")));
    assert!(labelled(&nodes, t!("sources.web-local-help")));
    click(cx, "source-web-switch-server");
    assert!(switched.load(Ordering::SeqCst));
}

#[gpui_kit::test]
fn url_normalization_and_insecure_warning(cx: &mut TestAppContext) {
    let engine = ScriptedEngine::with_health(sample_health("NAS", Capabilities::INDEXABLE));
    let (_, cx) = open(cx, engine, RouteKind::Onboarding);
    click(cx, "onboarding-way-server");
    type_into(cx, "source-address", "nas.example.com/");
    let nodes = tree_nodes(cx);
    assert!(labelled(
        &nodes,
        t!("sources.url-assumed-https", url = "https://nas.example.com")
    ));
    assert!(!labelled(&nodes, t!("sources.insecure")));

    // Clear and enter plain HTTP over the public internet.
    click(cx, "source-address");
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input("http://music.example.com/");
    frame(cx);
    let nodes = tree_nodes(cx);
    assert!(labelled(&nodes, t!("sources.insecure")));

    // Plain HTTP on localhost should not warn.
    click(cx, "source-address");
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input("http://localhost:4533/");
    frame(cx);
    let nodes = tree_nodes(cx);
    assert!(!labelled(&nodes, t!("sources.insecure")));
}

#[gpui_kit::test]
fn slow_server_ignores_stale_response(cx: &mut TestAppContext) {
    let (slow_tx, slow_rx) = oneshot::channel::<Result<QueryResult, CoreError>>();
    let slow_rx = Arc::new(Mutex::new(Some(slow_rx)));
    let rx_slot = slow_rx.clone();
    let engine = ScriptedEngine::new(move |query| match query {
        Query::TestSource { config, .. } if config.base_url.as_deref() == Some("https://slow.example.test") => {
            let rx = rx_slot.lock().expect("lock rx").take();
            Box::pin(async move {
                match rx {
                    Some(rx) => rx
                        .await
                        .unwrap_or_else(|_| Err(CoreError::new(ErrorCode::Cancelled, "cancelled"))),
                    None => Err(CoreError::new(ErrorCode::Offline, "gone")),
                }
            })
        }
        Query::TestSource { config, .. } if config.base_url.as_deref() == Some("https://fast.example.test") => {
            let h = sample_health("Fast Server", Capabilities::INDEXABLE);
            Box::pin(async move { Ok(QueryResult::SourceHealth(h)) })
        }
        _ => Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "unexpected")) }),
    });

    let (_, cx) = open(cx, engine, RouteKind::Onboarding);
    click(cx, "onboarding-way-server");
    type_into(cx, "source-address", "https://slow.example.test");
    cx.executor().advance_clock(Duration::from_millis(600));
    frame(cx);
    click(cx, "source-test");
    let testing_nodes = tree_nodes(cx);
    assert!(labelled(&testing_nodes, t!("sources.form-testing")));

    // Change address while slow probe is in flight.
    click(cx, "source-address");
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input("https://fast.example.test");
    cx.executor().advance_clock(Duration::from_millis(600));
    frame(cx);

    click(cx, "source-test");
    // Now let the stale slow probe finish with a different server name.
    let _ = slow_tx.send(Ok(QueryResult::SourceHealth(sample_health(
        "Stale Slow Server",
        Capabilities::INDEXABLE,
    ))));
    frame(cx);

    let nodes = tree_nodes(cx);
    assert!(has_text_containing(&nodes, "Fast Server"));
    assert!(!has_text_containing(&nodes, "Stale Slow Server"));
}

#[test]
fn onboarding_and_sources_look_right() {
    au_ui_kit::testing::shot("onboarding/welcome-dark", DESKTOP, ThemeMode::Dark, |window, cx| {
        let engine = FakeEngine::new();
        let ui = UiCx {
            engine,
            nav: Nav::new(route(RouteKind::Onboarding), cx),
        };
        ui.share(cx);
        let mut registry = Registry::default();
        au_ui_shell::register(&mut registry);
        registry.install(cx);
        Registry::open(route(RouteKind::Onboarding), &ui, window, cx)
    });

    let sample_sources = || SourcesSlice {
        sources: vec![
            SourceStatus {
                config: SourceConfig {
                    id: SourceId(1),
                    kind: SourceKind::Local,
                    name: "Lossless Archive".into(),
                    enabled: true,
                    priority: 10,
                    base_url: None,
                    username: None,
                    options: json!({
                        "roots": [
                            { "id": "root", "path": "D:/Music" },
                            { "id": "root-2", "path": "E:/Vinyl" }
                        ]
                    }),
                },
                state: SourceState::Syncing {
                    done: 120,
                    total: Some(900),
                },
                tracks: 900,
                last_sync_at: Some(1_760_000_000_000),
                capabilities: Capabilities::INDEXABLE | Capabilities::CHANGE_FEED,
            },
            SourceStatus {
                config: SourceConfig {
                    id: SourceId(2),
                    kind: SourceKind::Subsonic,
                    name: "Home Navidrome".into(),
                    enabled: true,
                    priority: 5,
                    base_url: Some("https://navidrome.example.test".into()),
                    username: Some("alice".into()),
                    options: json!({}),
                },
                state: SourceState::Idle,
                tracks: 248,
                last_sync_at: Some(1_760_010_000_000),
                capabilities: Capabilities::INDEXABLE | Capabilities::LYRICS,
            },
        ],
        ..Default::default()
    };

    au_ui_kit::testing::shot(
        "onboarding/sources-dark",
        DESKTOP,
        ThemeMode::Dark,
        move |window, cx| {
            let engine = FakeEngine::new();
            engine.set_sources(sample_sources());
            let ui = UiCx {
                engine,
                nav: Nav::new(route(RouteKind::Sources), cx),
            };
            ui.share(cx);
            let mut registry = Registry::default();
            au_ui_shell::register(&mut registry);
            registry.install(cx);
            Registry::open(route(RouteKind::Sources), &ui, window, cx)
        },
    );

    au_ui_kit::testing::shot(
        "onboarding/sources-narrow-dark",
        size(px(420.0), px(800.0)),
        ThemeMode::Dark,
        move |window, cx| {
            let engine = FakeEngine::new();
            engine.set_sources(sample_sources());
            let ui = UiCx {
                engine,
                nav: Nav::new(route(RouteKind::Sources), cx),
            };
            ui.share(cx);
            let mut registry = Registry::default();
            au_ui_shell::register(&mut registry);
            registry.install(cx);
            Registry::open(route(RouteKind::Sources), &ui, window, cx)
        },
    );
}

#[gpui_kit::test]
fn editing_connection_during_save_cancels_the_old_submission(cx: &mut TestAppContext) {
    let (tx, rx) = oneshot::channel();
    let mut pending = Some(rx);
    let engine = ScriptedEngine::new(move |_| {
        let rx = pending.take().expect("only the final check has started");
        Box::pin(async move { rx.await.expect("server responds") })
    });
    let (_, cx) = open(cx, engine.clone(), RouteKind::Sources);
    click(cx, "sources-add-button");
    click(cx, "sources-add-plugin");
    type_into(cx, "source-address", "music.example.test");
    click(cx, "source-form-submit");
    assert_eq!(test_source_queries(&engine).len(), 1);
    type_into(cx, "source-password", "changed");
    let _ = tx.send(Ok(QueryResult::SourceHealth(sample_health(
        "Previous",
        Capabilities::LIVE_SEARCH,
    ))));
    frame(cx);
    assert!(engine.intents().is_empty());
    assert!(element(cx, "source-form-submit").is_some());
}

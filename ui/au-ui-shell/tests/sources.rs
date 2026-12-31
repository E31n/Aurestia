//! Sources interactions that depend on the available width or on keyboard focus.
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::engine::{Query, QueryResult, SourceState, SourceStatus, SourcesSlice};
use au_contracts::ids::SourceId;
use au_contracts::nav::{Route, RouteKind};
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>) -> &mut VisualTestContext {
    let route = Route {
        kind: RouteKind::Sources,
        id: None,
        text: None,
    };
    let ui = cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
        let ui = UiCx {
            engine,
            nav: Nav::new(route.clone(), cx),
        };
        ui.share(cx);
        ui
    });
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let mut registry = Registry::default();
        au_ui_shell::register(&mut registry);
        registry.install(cx);
        let view = Registry::open(route, &ui, window, cx);
        Root::new(view, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    frame(cx);
    cx
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    frame(cx);
}

fn escape(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.press("escape", cx));
    frame(cx);
}

#[gpui_kit::test]
fn chooser_reflows_and_escape_returns_to_the_single_add_action(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let cx = open(cx, engine.clone());
    click(cx, "sources-add-button");
    cx.update(|window, _| {
        let first = window.find("sources-add-local").bounds();
        let second = window.find("sources-add-subsonic").bounds();
        assert_eq!(first.top(), second.top());
        assert!(first.right() <= second.left());
    });
    cx.simulate_resize(size(px(360.0), px(800.0)));
    frame(cx);
    cx.update(|window, _| {
        let first = window.find("sources-add-local").bounds();
        let second = window.find("sources-add-subsonic").bounds();
        assert!(first.bottom() <= second.top());
        assert!(second.left() >= px(0.0) && second.right() <= px(360.0));
    });
    escape(cx);
    cx.update(|window, _| assert_eq!(window.find("sources-add-button").focused(), Some(true)));

    click(cx, "sources-add-button");
    click(cx, "sources-add-plugin");
    click(cx, "source-address");
    cx.simulate_input("music.example.test");
    escape(cx);
    cx.update(|window, _| {
        assert!(window.try_find("source-form-submit").is_none());
        assert_eq!(window.find("sources-add-button").focused(), Some(true));
    });
    assert!(engine.intents().is_empty());
}

#[gpui_kit::test]
fn escape_closes_the_menu_then_library_picker_then_details(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let id = SourceId(7);
    engine.set_sources(SourcesSlice {
        sources: vec![SourceStatus {
            config: SourceConfig {
                id,
                name: "Home server".into(),
                kind: SourceKind::Jellyfin,
                base_url: Some("https://music.example.test".into()),
                enabled: true,
                username: None,
                priority: 1,
                options: json!({}),
            },
            capabilities: Capabilities::INDEXABLE,
            tracks: 12,
            state: SourceState::Idle,
            last_sync_at: None,
        }],
        ..Default::default()
    });
    engine.answer(
        Query::SourceLibraries { source: id },
        QueryResult::SourceLibraries(vec![("jazz".into(), "Jazz".into())]),
    );
    let cx = open(cx, engine.clone());
    click(cx, "source-details-7");
    click(cx, "libraries-open-7");
    click(cx, "source-menu-7");
    escape(cx);
    cx.update(|window, _| assert!(window.try_find("libraries-cancel-7").is_some()));
    escape(cx);
    cx.update(|window, _| {
        assert!(window.try_find("libraries-open-7").is_some());
        assert_eq!(window.find("source-details-7").expanded(), Some(true));
    });
    escape(cx);
    cx.update(|window, _| assert_eq!(window.find("source-details-7").expanded(), Some(false)));
    assert!(engine.intents().is_empty());
}

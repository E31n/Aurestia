//! A document, a skin and generated widget frames for the stage tests.
#![cfg(test)]

use std::sync::Arc;

use au_contracts::engine::HomeSlice;
use au_contracts::home::HomeDoc;
use au_contracts::nav::Route;
use au_contracts::theme::ThemeMode;
use au_contracts::widget::{Block, Node, WidgetFrame};
use au_testkit::FakeEngine;
use au_ui_kit::testing::theme;
use au_ui_kit::{Nav, Registry, UiCx};
use gpui_kit::{AnyView, App, Window};
use serde_json::json;

pub fn document() -> HomeDoc {
    serde_json::from_str(include_str!("../../../../plan/contracts/golden/signal-lobby.json")).expect("reference lobby")
}

pub fn words(label: &str) -> WidgetFrame {
    let block: Block = serde_json::from_value(json!({
        "kind":"text", "value":{"kind":"fixed","value":label}, "role":"body",
        "color":"ink", "align":"start", "lines":1, "scale":1
    }))
    .expect("text block");
    let mut root = Node {
        block,
        ..Node::default()
    };
    root.common.label = Some(label.into());
    WidgetFrame { root, revision: 1 }
}

pub fn fixture(doc: HomeDoc) -> HomeSlice {
    let skin = au_theme::skin::builtin_skins()
        .expect("bundled skins")
        .into_iter()
        .find(|skin| skin.id == doc.skin.id)
        .expect("skin of the document");
    HomeSlice {
        doc: Arc::new(doc),
        skin: Arc::new(skin),
        ..HomeSlice::default()
    }
}

pub fn engine(slice: HomeSlice) -> Arc<FakeEngine> {
    let engine = FakeEngine::new();
    engine.set_theme(theme(ThemeMode::Dark));
    for layout in [&slice.doc.layouts.landscape, &slice.doc.layouts.portrait] {
        for tile in &layout.tiles {
            engine.set_frame(&tile.id, words(&tile.widget));
        }
    }
    engine.set_home(slice);
    engine
}

pub fn page(route: Route, engine: Arc<FakeEngine>, window: &mut Window, cx: &mut App) -> (UiCx, AnyView) {
    let ui = UiCx {
        engine,
        nav: Nav::new(route.clone(), cx),
    };
    ui.share(cx);
    let mut registry = Registry::default();
    au_ui_home::register(&mut registry);
    registry.install(cx);
    let view = Registry::open(route, &ui, window, cx);
    (ui, view)
}

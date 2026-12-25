//! The logo that fills while the lobby is on its way.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::engine::{HomeSlice, ThemeSlice};
use au_contracts::home::{ArtProblem, ArtState};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{shot, theme};
use au_ui_kit::{Nav, Tokens, UiCx, set_theme};
use au_ui_shell::window::{Pour, Splash, logo};
use gpui_kit::component::Root;
use gpui_kit::{
    AnyView, AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div, point, px, size,
};

fn home(kind: RouteKind) -> Route {
    Route {
        kind,
        id: None,
        text: None,
    }
}

fn arrived() -> HomeSlice {
    let art = ArtState::Fallback {
        id: "dawn-relay".into(),
        reason: ArtProblem::Offline,
    };
    HomeSlice {
        scene: art.clone(),
        hero: art,
        ..HomeSlice::default()
    }
}

fn open(cx: &mut TestAppContext, kind: RouteKind, still: bool) -> (Arc<FakeEngine>, Entity<Splash>, &mut VisualTestContext) {
    let engine = FakeEngine::new();
    let slice = ThemeSlice {
        reduce_motion: still,
        ..theme(ThemeMode::Dark)
    };
    engine.set_theme(slice.clone());
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&slice, cx);
    });
    let mut splash = None;
    let owner = engine.clone();
    let (_, view) = cx.add_window_view(|window, cx| {
        let ui = UiCx {
            engine: owner,
            nav: Nav::new(home(kind), cx),
        };
        ui.share(cx);
        let body = cx.new(|cx| Splash::new(ui, cx));
        splash = Some(body.clone());
        Root::new(body, window, cx)
    });
    (engine, splash.expect("a splash"), view)
}

/// Draws one picture every 40 ms and answers whether the splash is gone after this time.
fn run(engine: &FakeEngine, splash: &Entity<Splash>, cx: &mut VisualTestContext, from: u64, ms: u64) -> bool {
    for now in (from..=from + ms).step_by(40) {
        engine.set_mono_ms(now);
        splash.update(cx, |_, cx| cx.notify());
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
    splash.read_with(cx, |splash, _| splash.done())
}

#[gpui_kit::test]
fn stays_until_the_lobby_is_there(cx: &mut TestAppContext) {
    let (engine, splash, cx) = open(cx, RouteKind::Home, false);
    assert!(!run(&engine, &splash, cx, 0, 2_000), "the scene is still loading");
    engine.set_home(arrived());
    assert!(run(&engine, &splash, cx, 2_040, 1_200));
}

#[gpui_kit::test]
fn never_waits_for_ever(cx: &mut TestAppContext) {
    let (engine, splash, cx) = open(cx, RouteKind::Home, false);
    assert!(run(&engine, &splash, cx, 0, 4_500));
}

#[gpui_kit::test]
fn a_click_ends_it(cx: &mut TestAppContext) {
    let (engine, splash, cx) = open(cx, RouteKind::Home, false);
    assert!(!run(&engine, &splash, cx, 0, 400));
    cx.simulate_click(point(px(200.0), px(200.0)), Modifiers::none());
    assert!(run(&engine, &splash, cx, 440, 600));
}

#[gpui_kit::test]
fn less_motion_is_shorter(cx: &mut TestAppContext) {
    let (engine, splash, cx) = open(cx, RouteKind::Tracks, true);
    assert!(run(&engine, &splash, cx, 0, 1_000));
}

#[test]
fn the_level_only_rises() {
    let mut pour = Pour::default();
    let mut last = 0.0;
    for step in 0..400 {
        pour.step(1.0 / 60.0, step > 90, false);
        assert!(pour.level >= last);
        assert!(step > 90 || pour.level < 0.85, "it waits below the brim");
        last = pour.level;
    }
    assert!(pour.done());
}

struct Still(Pour);

impl Render for Still {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        div().size_full().bg(tokens.background).child(logo(self.0, tokens.viz2))
    }
}

#[test]
fn pictures() {
    std::fs::create_dir_all(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/shots/splash")).expect("picture folder");
    for (name, time, level) in [("falling", 0.12, 0.0), ("half", 0.7, 0.5), ("nearly", 1.15, 0.95), ("full", 1.4, 1.0)] {
        shot(&format!("splash/{name}"), size(px(480.0), px(480.0)), ThemeMode::Dark, |_, cx| {
            let pour = Pour { time, level, full: 0.0 };
            AnyView::from(cx.new(|_| Still(pour)))
        });
    }
}

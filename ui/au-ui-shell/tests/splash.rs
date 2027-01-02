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
use au_ui_kit::{Nav, Tokens, UiCx, set_theme, windows_covered};
use au_ui_shell::window::{Pour, Splash, Water, logo};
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

fn open(
    cx: &mut TestAppContext,
    kind: RouteKind,
    still: bool,
) -> (Arc<FakeEngine>, Entity<Splash>, &mut VisualTestContext) {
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
    assert!(run(&engine, &splash, cx, 2_040, 2_000));
}

#[gpui_kit::test]
fn a_quick_start_shows_no_logo(cx: &mut TestAppContext) {
    let (engine, splash, cx) = open(cx, RouteKind::Home, false);
    assert!(!run(&engine, &splash, cx, 0, 200));
    assert!(cx.update(|_, cx| windows_covered(cx)), "the lobby waits behind it");
    engine.set_home(arrived());
    assert!(!run(&engine, &splash, cx, 240, 40), "it fades");
    assert!(
        cx.update(|_, cx| !windows_covered(cx)),
        "the lobby begins as soon as somebody sees it"
    );
    assert!(run(&engine, &splash, cx, 320, 400));

    let mut pour = Pour::default();
    for step in 0..60 {
        pour.step(1.0 / 60.0, step > 20, false);
        assert_eq!(pour.shown(), 0.0);
    }
    assert!(pour.done());
}

#[test]
fn a_late_lobby_does_not_wait_for_the_logo() {
    let mut pour = Pour::default();
    while pour.time < 1.0 {
        pour.step(1.0 / 60.0, false, false);
    }
    assert_eq!(pour.shown(), 1.0);
    for _ in 0..55 {
        pour.step(1.0 / 60.0, true, false);
    }
    assert!(pour.done(), "{pour:?}");
}

#[gpui_kit::test]
fn never_waits_for_ever(cx: &mut TestAppContext) {
    let (engine, splash, cx) = open(cx, RouteKind::Home, false);
    assert!(run(&engine, &splash, cx, 0, 5_500));
}

#[gpui_kit::test]
fn the_pointer_makes_waves(cx: &mut TestAppContext) {
    let (engine, splash, cx) = open(cx, RouteKind::Home, false);
    run(&engine, &splash, cx, 0, 1_000);
    let still = splash.read_with(cx, |splash, _| splash.water());
    assert_eq!(still, Water::default());
    let middle = cx.update(|window, _| window.viewport_size()) / 2.0;
    for step in 0..6 {
        let at = point(middle.width + px(step as f32 * 12.0), middle.height + px(60.0));
        cx.simulate_mouse_move(at, None, Modifiers::none());
    }
    run(&engine, &splash, cx, 1_040, 200);
    assert_ne!(splash.read_with(cx, |splash, _| splash.water()), still);
}

#[test]
fn waves_run_along_and_come_to_rest() {
    let mut water = Water::default();
    water.push(0.2, 1.5);
    water.step(0.05);
    let near = water.at(0.2);
    assert!(
        near > 0.01 && water.at(0.9).abs() < near / 10.0,
        "it begins where it was pushed"
    );
    let mut far = 0.0_f32;
    for _ in 0..60 {
        water.step(1.0 / 60.0);
        far = far.max(water.at(0.8).abs());
    }
    assert!(far > 0.002, "it arrives on the other side: {far}");
    for _ in 0..600 {
        water.step(1.0 / 60.0);
        assert!((0..=10).all(|i| water.at(i as f32 / 10.0).abs() <= 0.09));
    }
    assert!(
        (0..=10).all(|i| water.at(i as f32 / 10.0).abs() < 0.001),
        "it is flat again"
    );
}

#[gpui_kit::test]
fn reduced_motion_skips_the_fill_and_fade(cx: &mut TestAppContext) {
    let (engine, splash, cx) = open(cx, RouteKind::Tracks, true);
    assert!(run(&engine, &splash, cx, 0, 0));
}

#[gpui_kit::test]
fn reduced_motion_waits_for_the_lobby_without_requesting_animation_frames(cx: &mut TestAppContext) {
    let (engine, splash, cx) = open(cx, RouteKind::Home, true);
    assert!(!run(&engine, &splash, cx, 0, 0));
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
    engine.set_home(arrived());
    assert!(run(&engine, &splash, cx, 40, 0));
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

struct Still(Pour, Water);

impl Render for Still {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        div()
            .size_full()
            .bg(tokens.background)
            .child(logo(self.0, self.1, tokens.viz2))
    }
}

#[test]
fn pictures() {
    std::fs::create_dir_all(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/shots/splash")).expect("picture folder");
    for (name, time, level, push) in [
        ("empty", 0.0, 0.0, 0.0),
        ("half", 0.7, 0.5, 0.0),
        ("stirred", 0.7, 0.5, 1.6),
        ("full", 2.4, 1.0, 0.0),
    ] {
        shot(
            &format!("splash/{name}"),
            size(px(480.0), px(480.0)),
            ThemeMode::Dark,
            |_, cx| {
                let pour = Pour {
                    time,
                    level,
                    ..Pour::default()
                };
                let mut water = Water::default();
                water.push(0.4, push);
                water.step(0.1);
                AnyView::from(cx.new(|_| Still(pour, water)))
            },
        );
    }
}

#[test]
fn a_stalled_frame_does_not_restart_the_wait() {
    let mut pour = Pour::default();
    pour.step(0.04, false, false);
    pour.step(6.0, false, false);
    assert!(pour.done());
}

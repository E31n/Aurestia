//! Interaction on the visualiser page, including when there is no sound to animate it.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::time::Duration;

use au_contracts::nav::{Route, RouteKind};
use au_testkit::FakeEngine;
use au_ui_kit::testing::DESKTOP;
use au_ui_kit::{Nav, Registry, UiCx};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, point, px};

fn draw(view: &mut VisualTestContext) {
    view.run_until_parked();
    view.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn open(cx: &mut TestAppContext) -> &mut VisualTestContext {
    let route = Route {
        kind: RouteKind::Visualizer,
        id: None,
        text: None,
    };
    let ui = cx.update(|cx| {
        au_ui_kit::init(cx);
        let mut registry = Registry::default();
        au_ui_player::visualizer::register(&mut registry);
        registry.install(cx);
        let ui = UiCx {
            engine: FakeEngine::new(),
            nav: Nav::new(route.clone(), cx),
        };
        ui.share(cx);
        ui
    });
    let (_, view) = cx.add_window_view(|window, cx| {
        let page = Registry::open(route, &ui, window, cx);
        Root::new(page, window, cx)
    });
    view.simulate_resize(DESKTOP);
    draw(view);
    view
}

fn shown(view: &mut VisualTestContext, id: &'static str) -> bool {
    view.update(|window, _| window.try_find(id).is_some())
}

#[gpui_kit::test]
fn fullscreen_hides_pointer_and_controls(cx: &mut TestAppContext) {
    let view = open(cx);
    view.simulate_keystrokes("f");
    draw(view);
    assert!(view.update(|window, _| window.is_fullscreen()));
    view.simulate_mouse_move(point(px(120.0), px(112.0)), None, Modifiers::default());
    draw(view);
    assert!(!view.update(|window, _| window.last_input_was_keyboard()));
    view.executor().advance_clock(Duration::from_millis(1999));
    draw(view);
    assert!(shown(view, "visualizer-controls"));
    view.executor().advance_clock(Duration::from_millis(1));
    draw(view);
    assert!(!shown(view, "visualizer-controls"));
    // The test platform does not implement cursor hiding. Check that the window received the hide request.
    assert!(view.update(|window, _| window.last_input_was_keyboard()));
    view.simulate_mouse_move(point(px(185.0), px(162.0)), None, Modifiers::default());
    draw(view);
    assert!(shown(view, "visualizer-controls"));
    assert!(!view.update(|window, _| window.last_input_was_keyboard()));
    view.simulate_keystrokes("escape");
    draw(view);
    assert!(!view.update(|window, _| window.is_fullscreen()));
    view.executor().advance_clock(Duration::from_secs(3));
    draw(view);
    assert!(shown(view, "visualizer-controls"));
}

#[gpui_kit::test]
fn style_switch_with_arrows(cx: &mut TestAppContext) {
    let view = open(cx);
    assert!(shown(view, "visualizer.bars"));
    for (key, id) in [
        ("right", "visualizer.mirror"),
        ("right", "visualizer.ring"),
        ("left", "visualizer.mirror"),
        ("left", "visualizer.bars"),
        ("left", "visualizer.spectrogram"),
        ("right", "visualizer.bars"),
    ] {
        view.simulate_keystrokes(key);
        draw(view);
        assert!(shown(view, id), "{key} should show {id}");
    }
}

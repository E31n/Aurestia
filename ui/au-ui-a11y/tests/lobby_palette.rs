//! Exercise both window key handlers together, with the actual lobby behind the palette.
#![cfg(not(target_family = "wasm"))]

use au_contracts::engine::Query;
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Registry, UiCx, home, set_theme};
use au_ui_shell::window::Shell;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext};

fn draw(view: &mut VisualTestContext) {
    view.run_until_parked();
    view.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

#[gpui_kit::test]
fn palette_owns_keys_until_dismissed(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let ui = cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
        UiCx {
            engine: engine.clone(),
            nav: Nav::new(home(), cx),
        }
    });
    let (_, view) = cx.add_window_view(move |window, cx| {
        ui.share(cx);
        let mut registry = Registry::default();
        au_ui_shell::register(&mut registry);
        au_ui_home::register(&mut registry);
        let shell = cx.new(|_| Shell::new(ui, registry));
        Root::new(shell, window, cx)
    });
    view.simulate_resize(DESKTOP);
    draw(view);
    for (editing, query) in [(false, "ea"), (true, "ef")] {
        view.simulate_keystrokes("ctrl-k");
        draw(view);
        assert!(view.update(|window, cx| window.has_active_dialog(cx)));
        for letter in query.chars() {
            view.simulate_keystrokes(&letter.to_string());
            draw(view);
        }
        assert!(
            engine
                .asked()
                .iter()
                .any(|q| matches!(q, Query::Search { text, .. } if text == query))
        );
        view.simulate_keystrokes("escape");
        draw(view);
        assert!(!view.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(view.debug_bounds("editor-done").is_some(), editing);
        view.simulate_keystrokes("e");
        draw(view);
        assert_eq!(view.debug_bounds("editor-done").is_some(), !editing);
    }
}

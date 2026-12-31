#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::engine::{Intent, SettingKey, SettingsIntent, SettingsSlice};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Action;
use au_contracts::nav::{Route, RouteKind};
use au_testkit::FakeEngine;
use au_ui_kit::{Nav, Registry, UiCx};
use au_ui_shell::mini;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{TestAppContext, VisualTestContext};
use serde_json::json;

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    draw(cx);
}

fn screen(cx: &mut VisualTestContext) -> String {
    draw(cx);
    cx.update(|window, _| window.debug_a11y_tree_json()).unwrap()
}

#[gpui_kit::test]
fn settings_filters_effective_keys_and_edits_without_losing_other_shortcuts(cx: &mut TestAppContext) {
    cx.update(au_ui_kit::init);
    let engine = FakeEngine::new();
    let key = SettingKey::Ui("shortcuts".into());
    let mut settings = SettingsSlice::default();
    Arc::make_mut(&mut settings.values).insert(key.clone(), json!({"mute":"ctrl-9"}));
    engine.set_settings(settings.clone());
    let route = Route {
        kind: RouteKind::Settings,
        id: None,
        text: Some("shortcuts".into()),
    };
    let ui = cx.update(|cx| UiCx {
        engine: engine.clone(),
        nav: Nav::new(route.clone(), cx),
    });
    let (_, cx) = cx.add_window_view(move |window, cx| {
        ui.share(cx);
        let mut registry = Registry::default();
        au_ui_shell::register(&mut registry);
        registry.install(cx);
        Root::new(Registry::open(route, &ui, window, cx), window, cx)
    });
    cx.simulate_resize(au_ui_kit::testing::DESKTOP);
    cx.simulate_accessibility_activation();
    draw(cx);
    click(cx, "shortcut-filter");
    cx.simulate_input("CTRL+9");
    let filtered = screen(cx);
    assert!(filtered.contains("Mute or unmute") && filtered.contains("Ctrl+9"));
    assert!(!filtered.contains("Ctrl+K"));
    cx.simulate_input("xyz");
    assert!(screen(cx).contains("No matching shortcuts"));
    click(cx, "shortcut-filter-clear");
    click(cx, "shortcut-filter");
    cx.simulate_input("command palette");
    assert!(screen(cx).contains("Ctrl+K"));

    let before = engine.intents();
    click(cx, "shortcut-edit-shell.palette");
    cx.simulate_keystrokes("ctrl-9");
    assert!(screen(cx).contains("Already used by"));
    cx.simulate_keystrokes("enter");
    assert!(screen(cx).contains("This key is used for navigation"));
    cx.simulate_keystrokes("=");
    assert!(screen(cx).contains("This key is used for navigation"));
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(engine.intents(), before);

    click(cx, "shortcut-edit-shell.palette");
    cx.simulate_keystrokes("ctrl-j");
    for (action, value, label) in [
        (None, json!({"mute":"ctrl-9", "shell.palette":"ctrl-j"}), "Ctrl+J"),
        (
            Some("shortcut-clear-shell.palette"),
            json!({"mute":"ctrl-9", "shell.palette":""}),
            "No keys",
        ),
        (Some("shortcut-reset-shell.palette"), json!({"mute":"ctrl-9"}), "Ctrl+K"),
    ] {
        if let Some(action) = action {
            click(cx, action);
        }
        assert!(screen(cx).contains("Saving shortcut"));
        assert_eq!(
            engine.intents().last(),
            Some(&Intent::Settings(SettingsIntent::Set {
                key: key.clone(),
                value: value.clone(),
            }))
        );
        Arc::make_mut(&mut settings.values).insert(key.clone(), value);
        engine.set_settings(settings.clone());
        let updated = screen(cx);
        assert!(updated.contains("Shortcut updated") && updated.contains(label));
    }
    click(cx, "settings-edit-shortcuts");
    let panel = screen(cx);
    assert!(panel.contains("Your custom keys take priority in both presets"));
    assert!(panel.contains("Normal") && panel.contains("Vim"));
}

#[gpui_kit::test]
fn global_shortcuts_edit_clear_and_reset_without_overwriting_other_actions(cx: &mut TestAppContext) {
    cx.update(au_ui_kit::init);
    let engine = FakeEngine::new();
    let route = Route {
        kind: RouteKind::Settings,
        id: None,
        text: Some("desktop".into()),
    };
    let open = Action::new("app.open");
    let other = Action {
        args: json!({"id": "mute"}),
        grants: Some(vec![]),
        ..Action::new("app.command")
    };
    let defaults = BTreeMap::from([("Ctrl+Alt+A".into(), open.clone())]);
    let activations = Rc::new(RefCell::new(Vec::new()));
    let registered = activations.clone();
    let key = SettingKey::Ui("desktop.shortcuts".into());
    let mut settings = SettingsSlice::default();
    Arc::make_mut(&mut settings.values).insert(key.clone(), json!({"Ctrl+Alt+A": open, "Ctrl+Alt+B": other}));
    engine.set_settings(settings.clone());
    let ui = cx.update(|cx| {
        let ui = UiCx {
            engine: engine.clone(),
            nav: Nav::new(route.clone(), cx),
        };
        ui.share(cx);
        mini::connect_shortcuts(
            true,
            &settings,
            defaults,
            |chord, map| {
                if map.contains_key(chord) {
                    Err(CoreError::new(ErrorCode::Conflict, chord.to_owned()))
                } else {
                    Ok(())
                }
            },
            move |keys| {
                registered.borrow_mut().push(json!(keys));
                vec![]
            },
            cx,
        );
        ui
    });
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let mut registry = Registry::default();
        mini::desktop(&mut registry);
        au_ui_shell::register(&mut registry);
        registry.install(cx);
        Root::new(Registry::open(route, &ui, window, cx), window, cx)
    });
    cx.simulate_resize(au_ui_kit::testing::DESKTOP);
    cx.simulate_accessibility_activation();
    draw(cx);
    let before = engine.intents();
    click(cx, "global-edit-0");
    click(cx, "global-input");
    cx.simulate_input("Ctrl+Alt+B");
    click(cx, "global-save");
    assert_eq!(engine.intents(), before);
    assert_eq!(activations.borrow().len(), 1);
    assert!(
        cx.update(|window, _| window.debug_a11y_tree_json())
            .unwrap()
            .contains("already in use")
    );
    click(cx, "global-input");
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a backspace"
    } else {
        "ctrl-a backspace"
    });
    cx.simulate_input("Ctrl+Shift+F9");
    click(cx, "global-save");
    let changed = json!({"Ctrl+Shift+F9": open, "Ctrl+Alt+B": other});
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: key.clone(),
            value: changed.clone()
        }))
    );
    assert_eq!(activations.borrow().len(), 1, "wait for settings persistence");
    Arc::make_mut(&mut settings.values).insert(key.clone(), changed.clone());
    engine.set_settings(settings.clone());
    cx.update(|_, cx| mini::sync_shortcuts(&settings, cx));
    cx.update(|_, cx| mini::sync_shortcuts(&settings, cx));
    assert_eq!(activations.borrow().len(), 2, "unrelated settings do not rebind keys");
    assert_eq!(activations.borrow()[1], changed);
    draw(cx);
    click(cx, "global-clear-0");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: key.clone(),
            value: json!({"Ctrl+Alt+B": other})
        }))
    );
    // Clear another row before the first change has reached the settings slice.
    click(cx, "global-clear-1");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: key.clone(),
            value: json!({})
        }))
    );
    click(cx, "global-reset");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Reset { key }))
    );
    cx.update(|_, cx| mini::sync_shortcuts(&SettingsSlice::default(), cx));
    assert_eq!(activations.borrow()[2], json!({"Ctrl+Alt+A": open}));
    draw(cx);
    click(cx, "global-clear-0");
    cx.executor().advance_clock(std::time::Duration::from_secs(6));
    draw(cx);
    assert!(
        cx.update(|window, _| window.debug_a11y_tree_json())
            .unwrap()
            .contains("Could not confirm")
    );
    click(cx, "global-clear-0");
    assert_eq!(activations.borrow().len(), 3);
}

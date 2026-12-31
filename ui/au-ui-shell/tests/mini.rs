#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::engine::{Intent, PlaybackIntent, SettingKey, SettingsIntent, SettingsSlice};
use au_contracts::nav::{Route, RouteKind};
use au_testkit::FakeEngine;
use au_ui_kit::{Control, Nav, Registry, UiCx, home, t};
use au_ui_shell::mini::{Mini, options, remember};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext, Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds, WindowKind, point, px, size,
};
use serde_json::json;

#[test]
fn desktop_groups_existing_settings_once() {
    let mut reg = Registry::default();
    au_ui_shell::mini::desktop(&mut reg);
    au_ui_shell::register(&mut reg);
    let page = reg
        .pages()
        .iter()
        .find(|page| page.id == "desktop")
        .expect("desktop page");
    assert_eq!(t!(page.title).as_str(), "Desktop");
    for key in [SettingKey::DesktopCloseAction, SettingKey::DiscordPresence] {
        let pages: Vec<_> = reg
            .pages()
            .iter()
            .filter(|page| {
                page.rows
                    .iter()
                    .any(|row| matches!(&row.control, Control::Key(found) if *found == key))
            })
            .map(|page| page.id)
            .collect();
        assert_eq!(pages, ["desktop"]);
    }
    assert!(
        reg.commands()
            .iter()
            .any(|c| c.id == "desktop-quit" && c.widgets.is_none())
    );
}

#[gpui_kit::test]
fn saved_style_is_labelled_even_without_a_floating_window(cx: &mut TestAppContext) {
    cx.update(au_ui_kit::init);
    let engine = FakeEngine::new();
    let mut settings = SettingsSlice::default();
    Arc::make_mut(&mut settings.values).insert(SettingKey::Ui("mini.style".into()), json!("tiny"));
    engine.set_settings(settings);
    let route = Route {
        kind: RouteKind::Settings,
        id: None,
        text: Some("desktop".into()),
    };
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let ui = UiCx {
            engine,
            nav: Nav::new(route.clone(), cx),
        };
        ui.share(cx);
        let mut reg = Registry::default();
        au_ui_shell::mini::desktop(&mut reg);
        au_ui_shell::register(&mut reg);
        reg.install(cx);
        Root::new(Registry::open(route, &ui, window, cx), window, cx)
    });
    cx.simulate_resize(au_ui_kit::testing::DESKTOP);
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    let tree = cx.update(|window, _| window.debug_a11y_tree_json()).unwrap();
    assert!(tree.contains("Tiny, Selected"));
    assert!(!tree.contains("Standard, Selected"));
}

#[gpui_kit::test]
fn discord_settings_allow_opt_in_overrides_and_reset(cx: &mut TestAppContext) {
    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
    }
    fn assert_default_id(cx: &mut VisualTestContext) {
        let tree = cx
            .update(|window, _| window.debug_a11y_tree_json())
            .expect("settings tree");
        assert!(tree.contains("1586247275464630294"));
    }
    fn click(cx: &mut VisualTestContext, id: &'static str) {
        cx.update(|window, cx| window.click(id, cx));
        draw(cx);
    }
    fn replace(cx: &mut VisualTestContext, value: &str) {
        click(cx, "mini-id-input");
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a backspace"
        } else {
            "ctrl-a backspace"
        });
        if !value.is_empty() {
            cx.simulate_input(value);
        }
        draw(cx);
    }
    cx.update(au_ui_kit::init);
    let engine = FakeEngine::new();
    let route = Route {
        kind: RouteKind::Settings,
        id: None,
        text: Some("desktop".into()),
    };
    let ui = cx.update(|cx| {
        let ui = UiCx {
            engine: engine.clone(),
            nav: Nav::new(route.clone(), cx),
        };
        ui.share(cx);
        ui
    });
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let mut registry = Registry::default();
        au_ui_shell::mini::desktop(&mut registry);
        au_ui_shell::register(&mut registry);
        registry.install(cx);
        Root::new(Registry::open(route, &ui, window, cx), window, cx)
    });
    cx.simulate_resize(au_ui_kit::testing::DESKTOP);
    cx.simulate_accessibility_activation();
    draw(cx);
    for (id, width, height) in [
        ("mini-standard-preview", 160., 48.),
        ("mini-tiny-preview", 120., 28.),
        ("mini-artwork-preview", 96., 96.),
    ] {
        assert_eq!(
            cx.update(|window, _| window.find(id).bounds().size),
            size(px(width), px(height))
        );
    }
    cx.update(|window, _| {
        let cards = ["mini-standard", "mini-tiny", "mini-artwork"].map(|id| window.find(id).bounds());
        for pair in cards.windows(2) {
            assert_eq!(pair[0].top(), pair[1].top());
            assert_eq!(pair[0].bottom(), pair[1].bottom());
            assert!(pair[0].right() < pair[1].left());
        }
    });
    let blocked = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find("control-discord.presence").disabled().unwrap_or(false))
    };
    assert_default_id(cx);
    assert!(!blocked(cx));
    click(cx, "switch-discord.presence");
    assert!(engine.intents().contains(&Intent::Settings(SettingsIntent::Set {
        key: SettingKey::DiscordPresence,
        value: json!(true),
    })));

    let key = SettingKey::Ui("discord.application_id".into());
    let before = engine.intents();
    replace(cx, "0");
    click(cx, "mini-id-save");
    assert_eq!(engine.intents(), before);
    replace(cx, " 42 ");
    click(cx, "mini-id-save");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: key.clone(),
            value: json!("42"),
        }))
    );
    let mut settings = SettingsSlice::default();
    Arc::make_mut(&mut settings.values).insert(key.clone(), json!("42"));
    engine.set_settings(settings.clone());
    draw(cx);
    replace(cx, "");
    click(cx, "mini-id-save");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Reset { key: key.clone() }))
    );
    Arc::make_mut(&mut settings.values).insert(key.clone(), json!("bad"));
    engine.set_settings(settings.clone());
    draw(cx);
    assert!(blocked(cx));
    let count = engine.intents().len();
    click(cx, "mini-id-reset");
    assert_eq!(engine.intents().len(), count + 1);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Reset { key: key.clone() }))
    );
    Arc::make_mut(&mut settings.values).insert(key, json!("  "));
    engine.set_settings(settings.clone());
    draw(cx);
    assert_default_id(cx);
    assert!(!blocked(cx));
    Arc::make_mut(&mut settings.values).insert(SettingKey::PrivacyOfflineOnly, json!(true));
    engine.set_settings(settings);
    draw(cx);
    assert!(blocked(cx));
}

#[gpui_kit::test]
fn l2d_folder_setting_validates_saves_and_resets(cx: &mut TestAppContext) {
    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
    }
    fn click(cx: &mut VisualTestContext, id: &'static str) {
        cx.update(|window, cx| window.click(id, cx));
        draw(cx);
    }
    fn replace(cx: &mut VisualTestContext, value: &str) {
        click(cx, "mini-l2d-input");
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a backspace"
        } else {
            "ctrl-a backspace"
        });
        if !value.is_empty() {
            cx.simulate_input(value);
        }
        draw(cx);
    }
    cx.update(au_ui_kit::init);
    let engine = FakeEngine::new();
    let route = Route {
        kind: RouteKind::Settings,
        id: None,
        text: Some("desktop".into()),
    };
    let ui = cx.update(|cx| {
        let ui = UiCx {
            engine: engine.clone(),
            nav: Nav::new(route.clone(), cx),
        };
        ui.share(cx);
        ui
    });
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let mut registry = Registry::default();
        au_ui_shell::mini::desktop(&mut registry);
        au_ui_shell::register(&mut registry);
        registry.install(cx);
        Root::new(Registry::open(route, &ui, window, cx), window, cx)
    });
    cx.simulate_resize(size(px(1240.), px(1500.)));
    cx.simulate_accessibility_activation();
    draw(cx);

    let key = SettingKey::Ui("home.l2d_dir".into());
    let dir = std::env::temp_dir();
    let dir_text = dir.to_str().expect("temp dir utf-8");
    let missing = dir.join(format!("aurestia-missing-l2d-{}", std::process::id()));
    let before = engine.intents();
    replace(cx, missing.to_str().expect("missing dir utf-8"));
    click(cx, "mini-l2d-save");
    assert_eq!(engine.intents(), before);

    replace(cx, &format!(" {dir_text} "));
    click(cx, "mini-l2d-save");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: key.clone(),
            value: json!(dir_text),
        }))
    );
    let mut settings = SettingsSlice::default();
    Arc::make_mut(&mut settings.values).insert(key.clone(), json!(dir_text));
    engine.set_settings(settings);
    draw(cx);

    click(cx, "mini-l2d-reset");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Reset { key }))
    );
}

#[gpui_kit::test]
fn mini_player_remembers_its_place(cx: &mut TestAppContext) {
    cx.update(au_ui_kit::init);
    let engine = FakeEngine::new();
    let ui = cx.update(|cx| UiCx {
        engine: engine.clone(),
        nav: Nav::new(home(), cx),
    });
    let origin = point(px(80.0), px(104.0));
    remember(engine.as_ref(), origin);
    let intents = engine.intents();
    let [Intent::Settings(SettingsIntent::Set { key, value })] = intents.as_slice() else {
        panic!("expected one saved position");
    };
    assert_eq!(key, &SettingKey::Ui("mini".into()));
    engine.set_settings(SettingsSlice {
        values: Arc::new([(key.clone(), value.clone())].into()),
        ..Default::default()
    });
    for (tiny, width, height) in [(false, 320.0, 96.0), (true, 240.0, 56.0)] {
        let options = cx.update(|cx| options(&ui, tiny, cx));
        assert_eq!(options.kind, WindowKind::PopUp);
        assert_eq!(
            options.window_background,
            gpui_kit::WindowBackgroundAppearance::Transparent
        );
        assert!(!options.is_resizable);
        assert_eq!(
            options.window_bounds,
            Some(WindowBounds::Windowed(Bounds::new(origin, size(px(width), px(height)))))
        );
    }
}

#[gpui_kit::test]
fn tray_dialog_saves_the_choice(cx: &mut TestAppContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let engine = FakeEngine::new();
    let ui = cx.update(|cx| UiCx {
        engine: engine.clone(),
        nav: Nav::new(home(), cx),
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let bar = cx.new(|cx| Mini::new(ui, false, window, cx));
        Root::new(bar, window, cx)
    });
    cx.simulate_resize(size(px(800.0), px(600.0)));
    cx.run_until_parked();
    cx.update(|window, cx| au_ui_shell::mini::ask(engine.clone(), |_| {}, window, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let at = cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.find("mini-tray").bounds().center()
    });
    cx.simulate_click(at, Modifiers::none());
    assert!(engine.intents().contains(&Intent::Settings(SettingsIntent::Set {
        key: SettingKey::DesktopCloseAction,
        value: serde_json::json!("tray"),
    })));
}

#[gpui_kit::test]
fn tiny_transport_dispatches_playback(cx: &mut TestAppContext) {
    cx.update(au_ui_kit::init);
    let engine = FakeEngine::new();
    let ui = cx.update(|cx| UiCx {
        engine: engine.clone(),
        nav: Nav::new(home(), cx),
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let bar = cx.new(|cx| Mini::new(ui, true, window, cx));
        Root::new(bar, window, cx)
    });
    cx.simulate_resize(size(px(240.0), px(56.0)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    for id in ["mini-previous", "mini-play", "mini-next"] {
        let center = cx.update(|window, _| window.find(id).bounds().center());
        cx.simulate_click(center, Modifiers::none());
    }
    let controls: Vec<_> = engine
        .intents()
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::Playback(play) => Some(play),
            _ => None,
        })
        .collect();
    assert_eq!(
        controls,
        [PlaybackIntent::Previous, PlaybackIntent::Toggle, PlaybackIntent::Next]
    );
}

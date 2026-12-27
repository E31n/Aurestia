//! The interface face follows settings even when Appearance is closed.
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::engine::{Intent, SettingKey, SettingsIntent, SettingsSlice};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Registry, UiCx, font_family, set_theme, set_theme_paused, set_ui_font};
use au_ui_shell::window::Shell;
use gpui_kit::component::{Root, Theme};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext};
use serde_json::json;

#[gpui_kit::test]
fn interface_font_survives_colour_changes_without_replacing_explicit_faces(cx: &mut TestAppContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        let bundled = font_family();
        set_ui_font(Some("Sample Sans"), cx);
        assert_eq!(Theme::global(cx).font_family, "Sample Sans");
        set_theme_paused(true, cx);
        set_theme(&theme(ThemeMode::Light), cx);
        assert_eq!(Theme::global(cx).font_family, "Sample Sans");
        assert_eq!(Theme::global(cx).mono_font_family, bundled);
        assert_eq!(font_family(), bundled);
        set_ui_font(None, cx);
        assert_eq!(Theme::global(cx).font_family, bundled);
    });
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
}

#[gpui_kit::test]
fn missing_family_falls_back_at_startup_and_reset_removes_the_preference(cx: &mut TestAppContext) {
    let key = SettingKey::Ui("font.family".into());
    let mut settings = SettingsSlice::default();
    Arc::make_mut(&mut settings.values).insert(key.clone(), json!("Unavailable Aurestia test family"));
    let engine = FakeEngine::new();
    engine.set_settings(settings);
    let ui = cx.update(|cx| {
        au_ui_kit::init(cx);
        set_ui_font(Some("Previous Sans"), cx);
        let route = Route {
            kind: RouteKind::Settings,
            id: None,
            text: Some("settings.appearance.font-label".into()),
        };
        UiCx {
            engine: engine.clone(),
            nav: Nav::new(route, cx),
        }
    });
    let (_, cx) = cx.add_window_view(move |window, cx| {
        ui.share(cx);
        let mut registry = Registry::default();
        au_ui_shell::register(&mut registry);
        let shell = cx.new(|_| Shell::new(ui, registry));
        Root::new(shell, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    draw(cx);
    cx.update(|window, cx| {
        assert_eq!(Theme::global(cx).font_family, font_family());
        assert!(window.try_find("choices-ui.font.family").is_some());
        assert!(window.try_find("ui-font-preview").is_some());
        assert!(window.try_find("ui-font-missing").is_some());
        window.click("reset-ui.font.family", cx);
    });
    draw(cx);
    assert!(
        engine
            .intents()
            .contains(&Intent::Settings(SettingsIntent::Reset { key }))
    );

    cx.update(|_, cx| set_ui_font(Some("Previous Sans"), cx));
    engine.set_settings(SettingsSlice::default());
    draw(cx);
    cx.update(|window, cx| {
        assert_eq!(Theme::global(cx).font_family, font_family());
        assert!(window.try_find("ui-font-missing").is_none());
        assert!(window.try_find("reset-ui.font.family").is_none());
    });
}

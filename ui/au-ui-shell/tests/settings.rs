//! Settings: search, reset, privacy, logins and about, driven with the fake engine.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::engine::{
    Intent, LoginService, LoginState, LoginStatus, PluginChange, PluginOption, PluginOptionKind, PluginState,
    PluginStatus, Quality, SettingKey, SettingsIntent, SettingsSlice, SourceIntent, SourcesSlice, SystemSlice,
    WidgetsSlice,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Size as LobbySize;
use au_contracts::ids::{SourceId, WidgetId};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::platform::{Private, Secret, Service};
use au_contracts::theme::ThemeMode;
use au_contracts::widget::{Permission, WidgetInfo, WidgetKind, WidgetOrigin, WidgetState};
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, shot, theme};
use au_ui_kit::{Control, Nav, Registry, UiCx, set_theme, t};
use gpui_kit::component::Root;
use gpui_kit::test::{ElementSnapshot, TestWindowExt as _};
use gpui_kit::{AnyView, App, ElementId, TestAppContext, VisualTestContext, Window, px, size};
use serde_json::{Value, json};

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

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>) -> &mut VisualTestContext {
    open_with(cx, engine, |_| {})
}

fn open_with(cx: &mut TestAppContext, engine: Arc<FakeEngine>, register: fn(&mut Registry)) -> &mut VisualTestContext {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let ui = cx.update(|cx| {
        let ui = UiCx {
            engine,
            nav: Nav::new(route(RouteKind::Settings), cx),
        };
        ui.share(cx);
        ui
    });
    let open_ui = ui.clone();
    let (_, vcx) = cx.add_window_view(move |window, cx| {
        let mut registry = Registry::default();
        au_ui_shell::register(&mut registry);
        register(&mut registry);
        registry.install(cx);
        let view = Registry::open(route(RouteKind::Settings), &open_ui, window, cx);
        Root::new(view, window, cx)
    });
    vcx.simulate_resize(DESKTOP);
    frame(vcx);
    vcx
}

fn picture(window: &mut Window, cx: &mut App, engine: Arc<FakeEngine>) -> AnyView {
    let ui = UiCx {
        engine,
        nav: Nav::new(route(RouteKind::Settings), cx),
    };
    ui.share(cx);
    let mut registry = Registry::default();
    au_ui_shell::register(&mut registry);
    registry.install(cx);
    Registry::open(route(RouteKind::Settings), &ui, window, cx)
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

fn labelled(found: &[Value], expected: impl AsRef<str>) -> bool {
    let expected = expected.as_ref();
    found
        .iter()
        .any(|node| node["aria"]["role"].as_str() == Some("Label") && node["aria"]["value"].as_str() == Some(expected))
}

fn element(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<ElementSnapshot> {
    cx.update(|window, _| window.try_find(id))
}

fn click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    cx.update(|window, cx| window.click(id, cx));
    frame(cx);
}

fn disabled(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    element(cx, id).and_then(|node| node.disabled()).unwrap_or(false)
}

fn checked(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<bool> {
    element(cx, id).and_then(|node| node.checked())
}

fn settings(entries: &[(SettingKey, Value)], logins: Vec<LoginStatus>) -> SettingsSlice {
    let mut values = BTreeMap::new();
    for (key, value) in entries {
        values.insert(key.clone(), value.clone());
    }
    SettingsSlice {
        values: Arc::new(values),
        logins,
    }
}

fn set_logins(engine: &Arc<FakeEngine>, logins: Vec<LoginStatus>) {
    engine.set_settings(settings(&[], logins));
}

fn widget(id: &str, name: &str, host: Option<&str>) -> WidgetInfo {
    WidgetInfo {
        id: WidgetId(id.to_owned()),
        name: name.to_owned(),
        version: "1.0.0".to_owned(),
        author: "Test".to_owned(),
        kind: WidgetKind::Script,
        origin: WidgetOrigin::Installed,
        grants: host
            .map(|host| vec![Permission::Net { host: host.to_owned() }])
            .unwrap_or_default(),
        min: LobbySize { w: 4.0, h: 2.0 },
        default: LobbySize { w: 4.0, h: 2.0 },
        max: LobbySize { w: 8.0, h: 4.0 },
        settings: Vec::new(),
        emblem: None,
        state: WidgetState::Ready,
    }
}

#[gpui_kit::test]
fn embedded_sound_uses_the_whole_settings_row(cx: &mut TestAppContext) {
    use au_ui_kit::{SettingRow, SettingsPage};
    use gpui_kit::{
        AppContext as _, Context, InteractiveElement as _, IntoElement, Render, Styled as _, TestSupportExt as _, div,
    };

    // Player and shell are sibling crates. Exercise the shell side of the registration here.
    struct Editor;
    impl Render for Editor {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().id("embedded-editor").test_support().w_full().h(px(280.))
        }
    }

    let cx = open_with(cx, FakeEngine::new(), |registry| {
        registry.settings(SettingsPage {
            id: "sound",
            title: "sound.title",
            icon: "tuning-square",
            order: 30,
            rows: vec![SettingRow {
                label: "sound.equalizer",
                help: "sound.help",
                control: Control::Custom(|_, _, _, cx| cx.new(|_| Editor).into()),
            }],
        });
    });
    click(cx, "settings-page-sound");
    for width in [1280., 360.] {
        cx.simulate_resize(size(px(width), px(1000.)));
        frame(cx);
        cx.update(|window, _| {
            let row = window.find("settings-row-sound.equalizer").bounds();
            let editor = window.find("embedded-editor").bounds();
            assert_eq!(editor.left(), row.left());
            assert_eq!(editor.right(), row.right());
            assert!(editor.top() >= row.top() + px(50.));
        });
    }
}

#[gpui_kit::test]
fn shuffle_tracks_leave_room_for_values_and_fingers(cx: &mut TestAppContext) {
    let cx = open(cx, FakeEngine::new());
    for width in [1280., 320.] {
        cx.simulate_resize(size(px(width), px(1600.)));
        frame(cx);
        cx.update(|window, _| {
            let mut previous = None;
            for i in 0..5usize {
                let track = window.find(("shuffle-track", i)).bounds();
                let value = window.find(("shuffle-readout", i)).bounds();
                assert!(track.size.height >= px(44.) && track.size.width >= px(180.));
                assert!(value.right() <= px(width) && value.size.width > px(0.));
                assert!(value.bottom() <= track.top() || value.left() >= track.right());
                if let Some(bottom) = previous {
                    assert!(track.top() - bottom >= px(12.));
                }
                previous = Some(track.bottom());
            }
        });
    }
}

#[gpui_kit::test]
fn settings_rows_have_space_and_reflow_on_a_phone(cx: &mut TestAppContext) {
    let cx = open(cx, FakeEngine::new());
    let bounds = |cx: &mut VisualTestContext, id: &'static str| cx.update(|window, _| window.find(id).bounds());
    let wifi = bounds(cx, "choices-playback.quality.wifi");
    let metered = bounds(cx, "choices-playback.quality.metered");
    let toggle = bounds(cx, "switch-playback.autoplay");
    assert!(wifi.size.height >= px(36.));
    assert_eq!(wifi.right(), metered.right());
    assert!(metered.top() - wifi.bottom() >= px(28.));
    assert!(toggle.size.width >= px(44.) && toggle.size.height >= px(24.));
    assert!(bounds(cx, "settings-page-playback").size.height >= px(40.));

    cx.simulate_resize(size(px(320.), px(640.)));
    frame(cx);
    let narrow = bounds(cx, "choices-playback.quality.wifi");
    assert!(narrow.left() >= px(12.) && narrow.right() <= px(308.));
    assert!(narrow.left() < px(48.), "the picker moves below the description");
    assert!(bounds(cx, "choices-playback.quality.metered").top() > narrow.bottom());
}

#[gpui_kit::test]
fn playback_seek_step_choices(cx: &mut TestAppContext) {
    let key = SettingKey::PlaybackSeekStep;
    assert_eq!(key.default_value(), json!(5));
    for seconds in 0..=u8::MAX {
        assert_eq!(key.check(&json!(seconds)).is_ok(), matches!(seconds, 5 | 10 | 30));
    }
    let engine = FakeEngine::new();
    engine.set_settings(settings(&[(key, json!(30))], Vec::new()));
    let cx = open(cx, engine);
    assert!(labelled(&tree_nodes(cx), t!("settings.playback.seek-step-label")));
    assert!(element(cx, "choices-playback.seek_step").is_some());
    assert!(element(cx, "reset-playback.seek_step").is_some());
}

#[gpui_kit::test]
fn search_finds_by_label_and_help_text(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let cx = open(cx, engine);
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, t!("settings.playback.autoplay-label")));
    assert!(!labelled(&shown, t!("settings.appearance.contrast-label")));

    click(cx, "settings-search");
    cx.simulate_input("contrast");
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(
        labelled(&shown, t!("settings.appearance.contrast-label")),
        "a setting is found by its label"
    );
    assert!(labelled(&shown, t!("settings.appearance.contrast-help")));
    assert!(
        !labelled(&shown, t!("settings.playback.autoplay-label")),
        "other settings are filtered out"
    );

    for _ in 0.."contrast".len() {
        cx.simulate_keystrokes("backspace");
    }
    frame(cx);
    cx.simulate_input("tray");
    frame(cx);
    let shown = tree_nodes(cx);
    let help = t!("settings.playback.close-help");
    assert!(help.to_lowercase().contains("tray"));
    assert!(
        labelled(&shown, t!("settings.playback.close-label")),
        "a setting is found by a word in its help text"
    );
    assert!(!labelled(&shown, t!("settings.playback.autoplay-label")));
}

#[gpui_kit::test]
fn keyboard_can_find_and_toggle_modified_settings(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_settings(settings(&[(SettingKey::PlaybackAutoplay, json!(false))], Vec::new()));
    let cx = open(cx, engine);
    let label = t!("settings.modified-count", count = "1");
    assert!(
        tree_nodes(cx)
            .iter()
            .any(|node| node["aria"]["label"] == label.as_str())
    );
    let mut reached = false;
    for _ in 0..32 {
        cx.update(|window, cx| window.focus_next(cx));
        frame(cx);
        let tree: Value = serde_json::from_str(&cx.update(|window, _| window.debug_a11y_tree_json()).unwrap()).unwrap();
        if let Some(id) = tree["gpui_focus"].as_str()
            && tree["nodes"][id]["aria"]["label"] == label.as_str()
        {
            reached = true;
            break;
        }
    }
    assert!(reached, "Modified is reachable with Tab");
    let key = gpui_kit::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: key.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui_kit::KeyUpEvent { keystroke: key });
    frame(cx);
    assert_eq!(element(cx, "settings-modified").and_then(|e| e.selected()), Some(true));
    assert!(!labelled(&tree_nodes(cx), t!("settings.playback.automix-label")));
}

#[gpui_kit::test]
fn modified_combines_with_search_and_updates_after_reset(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_settings(settings(
        &[
            (SettingKey::PlaybackAutoplay, json!(false)),
            (SettingKey::ThemeContrast, json!(71)),
        ],
        Vec::new(),
    ));
    let cx = open(cx, engine.clone());
    click(cx, "settings-modified");
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, t!("settings.playback.autoplay-label")));
    assert!(labelled(&shown, t!("settings.appearance.contrast-label")));
    assert!(!labelled(&shown, t!("settings.playback.automix-label")));
    click(cx, "settings-search");
    cx.simulate_input("contrast appearance");
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, t!("settings.appearance.contrast-label")));
    assert!(!labelled(&shown, t!("settings.playback.autoplay-label")));
    click(cx, "settings-search-clear");
    engine.set_settings(settings(&[], Vec::new()));
    frame(cx);
    assert!(labelled(&tree_nodes(cx), t!("settings.modified-empty")));
    click(cx, "settings-page-playback");
    assert!(labelled(&tree_nodes(cx), t!("settings.playback.automix-label")));
}

#[cfg(windows)]
#[gpui_kit::test]
fn lightweight_tray_defaults_on_and_saves_explicit_off(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let key = SettingKey::Ui(SettingsSlice::LIGHTWEIGHT_TRAY.into());
    let cx = open(cx, engine.clone());
    click(cx, "settings-page-playback");
    click(cx, "settings-search");
    cx.simulate_input("Lightweight tray");
    frame(cx);
    let id = "switch-ui.tray.lightweight";
    assert_eq!(checked(cx, id), Some(true));
    click(cx, id);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: key.clone(),
            value: json!(false)
        }))
    );
    engine.set_settings(settings(&[(key.clone(), json!(false))], Vec::new()));
    frame(cx);
    assert_eq!(checked(cx, id), Some(false));
    click(cx, id);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Reset { key }))
    );
}

#[gpui_kit::test]
fn data_saver_requires_a_running_plugin_and_allows_opting_out(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let key = SettingKey::Ui(SettingsSlice::DATA_SAVER.into());
    let cx = open(cx, engine.clone());
    let id = "switch-ui.playback.data_saver";
    assert_eq!(checked(cx, id), Some(false));
    assert!(disabled(cx, id));
    engine.set_settings(settings(&[(key.clone(), json!(true))], Vec::new()));
    frame(cx);
    assert!(!disabled(cx, id));
    click(cx, id);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Reset { key }))
    );
}

#[gpui_kit::test]
fn prefer_online_lyrics_is_opt_in(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let cx = open(cx, engine.clone());
    click(cx, "settings-search");
    cx.simulate_input("prefer online lyrics");
    frame(cx);
    let id = "switch-ui.lyrics.prefer_online";
    assert_eq!(checked(cx, id), Some(false));
    click(cx, id);
    let key = SettingKey::Ui(SettingsSlice::PREFER_ONLINE_LYRICS.into());
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: key.clone(),
            value: json!(true),
        }))
    );
    engine.set_settings(settings(&[(key, json!(true))], Vec::new()));
    frame(cx);
    assert_eq!(checked(cx, id), Some(true));
}

#[gpui_kit::test]
fn sidebar_details_can_be_hidden(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let cx = open(cx, engine.clone());
    click(cx, "settings-search");
    cx.simulate_input("sidebar details");
    frame(cx);
    let id = "switch-ui.sidebar.details";
    assert_eq!(checked(cx, id), Some(true));
    click(cx, id);
    let key = SettingKey::Ui("sidebar.details".into());
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: key.clone(),
            value: json!(false),
        }))
    );
    engine.set_settings(settings(&[(key.clone(), json!(false))], Vec::new()));
    frame(cx);
    assert_eq!(checked(cx, id), Some(false));
    click(cx, id);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Reset { key }))
    );
}

#[gpui_kit::test]
fn cover_memory_cache_is_opt_in(cx: &mut TestAppContext) {
    memory_cache_toggle(cx, au_ui_kit::cover::MEMORY_SETTING, "switch-ui.covers.keep_in_memory");
}

#[cfg(not(any(target_family = "wasm", target_os = "android")))]
#[gpui_kit::test]
fn song_memory_cache_is_opt_in(cx: &mut TestAppContext) {
    memory_cache_toggle(
        cx,
        au_contracts::engine::SettingsSlice::SONG_MEMORY,
        "switch-ui.songs.keep_in_memory",
    );
}

fn memory_cache_toggle(cx: &mut TestAppContext, name: &str, id: &'static str) {
    let engine = FakeEngine::new();
    let key = SettingKey::Ui(name.into());
    let cx = open(cx, engine.clone());
    click(cx, "settings-page-downloads");
    click(cx, "settings-search");
    cx.simulate_input(if name == au_ui_kit::cover::MEMORY_SETTING {
        "recent covers"
    } else {
        "streamed songs in memory"
    });
    frame(cx);
    assert_eq!(checked(cx, id), Some(false));
    click(cx, id);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: key.clone(),
            value: json!(true),
        }))
    );
    engine.set_settings(settings(&[(key.clone(), json!(true))], Vec::new()));
    frame(cx);
    assert_eq!(checked(cx, id), Some(true));
    click(cx, id);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Reset { key }))
    );
}

#[gpui_kit::test]
fn album_blur_is_modified_only_away_from_its_default(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let key = SettingKey::Ui(au_ui_kit::backdrop::BLUR_SETTING.into());
    engine.set_settings(settings(&[(key.clone(), json!(30))], Vec::new()));
    let cx = open(cx, engine.clone());
    click(cx, "settings-modified");
    assert!(labelled(&tree_nodes(cx), t!("settings.appearance.blur-label")));
    engine.set_settings(settings(&[(key, json!(67))], Vec::new()));
    frame(cx);
    assert!(!labelled(&tree_nodes(cx), t!("settings.appearance.blur-label")));
}

#[gpui_kit::test]
fn animations_switch_releases_the_reduced_motion_override(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let cx = open(cx, engine.clone());
    click(cx, "settings-page-animations");
    let id = "switch-theme.reduce_motion";
    let key = SettingKey::ThemeReduceMotion;
    assert!(labelled(&tree_nodes(cx), t!("settings.animations.enabled-help")));
    assert_eq!(checked(cx, id), Some(true));
    click(cx, id);
    let disable = Intent::Settings(SettingsIntent::Set {
        key: key.clone(),
        value: json!(true),
    });
    assert_eq!(engine.intents(), vec![disable.clone()]);
    engine.set_settings(settings(&[(key.clone(), json!(true))], Vec::new()));
    frame(cx);
    assert_eq!(checked(cx, id), Some(false));
    click(cx, id);
    assert_eq!(
        engine.intents(),
        vec![disable, Intent::Settings(SettingsIntent::Reset { key: key.clone() })]
    );
    // The old explicit "do not reduce" setting also permits animations.
    engine.set_settings(settings(&[(key, json!(false))], Vec::new()));
    frame(cx);
    assert_eq!(checked(cx, id), Some(true));
}

#[gpui_kit::test]
fn category_switches_keep_their_own_preferences_with_the_master_off(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let key = SettingKey::Ui("animations.hover".into());
    engine.set_settings(settings(&[(SettingKey::ThemeReduceMotion, json!(true))], Vec::new()));
    let cx = open(cx, engine.clone());
    click(cx, "settings-page-animations");
    let id = "switch-ui.animations.hover";
    assert_eq!(checked(cx, id), Some(true));
    click(cx, id);
    assert_eq!(
        engine.intents(),
        vec![Intent::Settings(SettingsIntent::Set {
            key: key.clone(),
            value: json!(false),
        })]
    );
    engine.set_settings(settings(&[(key.clone(), json!(false))], Vec::new()));
    frame(cx);
    assert_eq!(checked(cx, id), Some(false));
    assert_eq!(checked(cx, "switch-ui.animations.controls"), Some(true));
    click(cx, id);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Reset { key }))
    );
}

#[gpui_kit::test]
fn reset_single_setting(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_settings(settings(
        &[
            (SettingKey::PlaybackAutoplay, json!(false)),
            (
                SettingKey::PlaybackQualityWifi,
                serde_json::to_value(Quality::Kbps320).expect("a quality"),
            ),
        ],
        Vec::new(),
    ));
    let cx = open(cx, engine.clone());
    assert_eq!(checked(cx, "switch-playback.autoplay"), Some(false));
    let reset = element(cx, "reset-playback.autoplay").expect("the undo of the changed setting");
    let undo_label = t!(
        "settings.reset",
        name = t!("settings.playback.autoplay-label").to_string()
    );
    assert_eq!(reset.label(), Some(undo_label.as_str()));
    let shown = tree_nodes(cx);
    assert!(labelled(
        &shown,
        t!("settings.default-value", value = t!("settings.on").to_string())
    ));
    assert!(labelled(
        &shown,
        t!(
            "settings.default-value",
            value = t!("settings.quality-original").to_string()
        )
    ));

    click(cx, "reset-playback.autoplay");
    assert_eq!(
        engine.intents(),
        vec![Intent::Settings(SettingsIntent::Reset {
            key: SettingKey::PlaybackAutoplay,
        })],
        "the undo resets only its own setting"
    );

    engine.set_settings(settings(
        &[(
            SettingKey::PlaybackQualityWifi,
            serde_json::to_value(Quality::Kbps320).expect("a quality"),
        )],
        Vec::new(),
    ));
    frame(cx);
    assert!(element(cx, "reset-playback.autoplay").is_none());
    assert!(element(cx, "reset-playback.quality.wifi").is_some());
    assert_eq!(checked(cx, "switch-playback.autoplay"), Some(true));
    let shown = tree_nodes(cx);
    assert!(!labelled(
        &shown,
        t!("settings.default-value", value = t!("settings.on").to_string())
    ));
    assert!(labelled(
        &shown,
        t!(
            "settings.default-value",
            value = t!("settings.quality-original").to_string()
        )
    ));
}

#[gpui_kit::test]
fn privacy_lists_every_service(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_widgets(WidgetsSlice {
        installed: vec![
            widget("dev.example.clock", "Clock", Some("api.example.test")),
            widget("dev.example.weather", "Weather", Some("weather.example.test")),
            widget("dev.example.local", "Local notes", None),
        ],
        ..WidgetsSlice::default()
    });
    let cx = open(cx, engine);
    click(cx, "settings-page-privacy");
    let shown = tree_nodes(cx);
    click(cx, "settings-page-scrobbling");
    let scrobbling = tree_nodes(cx);
    click(cx, "settings-page-privacy");
    let services = [
        Service::Source(SourceId(1)),
        Service::Lrclib,
        Service::ListenBrainz,
        Service::LastFm,
        Service::Art,
        Service::Translate,
        Service::Relay,
        Service::Widget(WidgetId("dev.example.clock".into())),
        Service::Widget(WidgetId("dev.example.weather".into())),
        Service::Assets,
    ];
    for service in services {
        match &service {
            Service::Source(_) => {
                assert!(
                    labelled(&shown, t!("settings.privacy.sources-label")),
                    "{service:?} has a row"
                );
                assert!(
                    labelled(&shown, t!("settings.privacy.sources-help")),
                    "{service:?} says what it does"
                );
            }
            Service::Lrclib => {
                assert!(
                    labelled(&shown, t!("settings.privacy.lrclib-label")),
                    "{service:?} has a row"
                );
                assert!(
                    labelled(&shown, t!("settings.privacy.lrclib-help")),
                    "{service:?} says what is sent"
                );
            }
            Service::ListenBrainz => {
                assert!(
                    labelled(&scrobbling, t!("settings.privacy.listenbrainz-label")),
                    "{service:?} has a row"
                );
                assert!(
                    labelled(&scrobbling, t!("settings.privacy.listenbrainz-help")),
                    "{service:?} says what is sent"
                );
            }
            Service::LastFm => {
                assert!(
                    labelled(&scrobbling, t!("settings.privacy.lastfm-label")),
                    "{service:?} has a row"
                );
                assert!(
                    labelled(&scrobbling, t!("settings.privacy.lastfm-help")),
                    "{service:?} says what is sent"
                );
            }
            Service::Art => {
                assert!(
                    labelled(&shown, t!("settings.privacy.art-label")),
                    "{service:?} has a row"
                );
                assert!(
                    labelled(&shown, t!("settings.privacy.art-help")),
                    "{service:?} says what is sent"
                );
            }
            Service::Translate => {
                assert!(
                    labelled(&shown, t!("settings.privacy.translate-label")),
                    "{service:?} has a row"
                );
                assert!(
                    labelled(&shown, t!("settings.privacy.translate-help")),
                    "{service:?} says what is sent"
                );
            }
            Service::Relay => {
                assert!(
                    labelled(&shown, t!("settings.privacy.relay-label")),
                    "{service:?} has a row"
                );
                assert!(
                    labelled(&shown, t!("settings.privacy.relay-help")),
                    "{service:?} says what it does"
                );
            }
            Service::Widget(id) => {
                let row = format!("service-widget-{}", id.0);
                assert!(element(cx, row).is_some(), "{service:?} has a row of its own");
            }
            Service::Assets => {
                assert!(
                    labelled(&shown, t!("settings.privacy.assets-label")),
                    "{service:?} has a row"
                );
                assert!(
                    labelled(&shown, t!("settings.privacy.assets-help")),
                    "{service:?} says what is sent"
                );
            }
            _ => panic!("a new service variant needs a row here and a test of its own"),
        }
    }
    assert!(labelled(&shown, "Clock"));
    assert!(labelled(&shown, "Weather"));
    assert!(labelled(
        &shown,
        t!("settings.privacy.widget-help-one", host = "api.example.test")
    ));
    assert!(labelled(
        &shown,
        t!("settings.privacy.widget-help-one", host = "weather.example.test")
    ));
    assert!(
        !labelled(&shown, "Local notes"),
        "a widget without network access has no row on this page"
    );
}

#[gpui_kit::test]
fn offline_only_disables_the_rest(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_settings(settings(&[(SettingKey::PrivacyOfflineOnly, json!(true))], Vec::new()));
    engine.set_widgets(WidgetsSlice {
        installed: vec![widget("dev.example.clock", "Clock", Some("api.example.test"))],
        ..WidgetsSlice::default()
    });
    let cx = open(cx, engine.clone());
    click(cx, "settings-page-privacy");
    assert_eq!(checked(cx, "switch-privacy.offline_only"), Some(true));
    assert!(
        !disabled(cx, "switch-privacy.offline_only"),
        "the switch itself stays usable"
    );

    for id in [
        "control-lyrics.online",
        "control-art.zerochan_user",
        "control-lyrics.translate_service",
        "service-relay",
        "service-assets",
        "service-widget-dev.example.clock",
    ] {
        assert!(element(cx, id).is_some(), "{id} is on the privacy page");
        assert!(disabled(cx, id), "{id} is disabled while Offline only is on");
    }
    assert!(!disabled(cx, "service-source"), "the user's own sources keep working");

    click(cx, "settings-page-scrobbling");
    for id in ["control-scrobble.listenbrainz", "control-scrobble.lastfm"] {
        assert!(element(cx, id).is_some());
        assert!(disabled(cx, id));
    }
    click(cx, "settings-page-privacy");
    let before = engine.intents().len();
    click(cx, "switch-lyrics.online");
    assert_eq!(engine.intents().len(), before, "a blocked service cannot be changed");

    click(cx, "switch-privacy.offline_only");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: SettingKey::PrivacyOfflineOnly,
            value: json!(false),
        }))
    );

    engine.set_settings(settings(&[(SettingKey::PrivacyOfflineOnly, json!(false))], Vec::new()));
    frame(cx);
    for id in [
        "control-lyrics.online",
        "control-art.zerochan_user",
        "control-lyrics.translate_service",
        "service-relay",
        "service-assets",
        "service-widget-dev.example.clock",
    ] {
        assert!(!disabled(cx, id), "{id} works again");
    }
    click(cx, "settings-page-scrobbling");
    for id in ["control-scrobble.listenbrainz", "control-scrobble.lastfm"] {
        assert!(element(cx, id).is_some());
        assert!(!disabled(cx, id));
    }
    click(cx, "settings-page-privacy");
    assert!(!disabled(cx, "service-source"));
    click(cx, "switch-lyrics.online");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: SettingKey::LyricsOnline,
            value: json!(false),
        }))
    );
}

#[gpui_kit::test]
fn a_language_is_chosen_from_a_list(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_settings(settings(&[(SettingKey::LyricsTranslateTo, json!("tlh"))], Vec::new()));
    let cx = open(cx, engine.clone());
    click(cx, "settings-page-lyrics");
    assert!(
        element(cx, "input-lyrics.translate_to").is_none(),
        "nobody types a language tag"
    );
    // The list has a field to search it. What is set now stays, though it has no name here.
    click(cx, "choices-lyrics.translate_to");
    cx.simulate_input("portuguese (b");
    frame(cx);
    cx.simulate_keystrokes("down enter");
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: SettingKey::LyricsTranslateTo,
            value: json!("pt-BR"),
        }))
    );

    click(cx, "settings-page-appearance");
    click(cx, "settings-search");
    cx.simulate_input("language");
    frame(cx);
    click(cx, "choices-app.language");
    cx.simulate_keystrokes("down enter");
    frame(cx);
    assert!(matches!(
        engine.intents().last(),
        Some(Intent::Settings(SettingsIntent::Set { key: SettingKey::AppLanguage, value })) if value == "en"
    ));

    click(cx, "settings-search-clear");
    click(cx, "settings-page-downloads");
    assert!(element(cx, "input-downloads.folder").is_none() && element(cx, "choose-folder").is_some());
}

#[gpui_kit::test]
fn logins(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let cx = open(cx, engine.clone());
    click(cx, "settings-page-scrobbling");

    click(cx, "listenbrainz-token");
    cx.simulate_input("lb-token-123");
    frame(cx);
    assert!(
        !format!("{:?}", tree_nodes(cx)).contains("lb-token-123"),
        "the token stays masked"
    );
    click(cx, "listenbrainz-connect");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Login {
            service: LoginService::ListenBrainz,
            secret: Some(Secret::new("lb-token-123")),
        }))
    );

    set_logins(
        &engine,
        vec![LoginStatus {
            service: LoginService::ListenBrainz,
            state: LoginState::Waiting {
                url: Private::new("https://example.test/finish"),
            },
        }],
    );
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, t!("settings.login.waiting")));

    set_logins(
        &engine,
        vec![LoginStatus {
            service: LoginService::ListenBrainz,
            state: LoginState::On { name: "luna".into() },
        }],
    );
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, t!("settings.login.on", name = "luna")));
    assert!(element(cx, "listenbrainz-logout").is_some(), "there is a way out");
    click(cx, "listenbrainz-logout");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Logout {
            service: LoginService::ListenBrainz,
        }))
    );

    assert!(element(cx, "lastfm-login").is_some());
    click(cx, "lastfm-login");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Login {
            service: LoginService::LastFm,
            secret: None,
        })),
        "Last.fm signs in through the browser"
    );

    set_logins(
        &engine,
        vec![
            LoginStatus {
                service: LoginService::ListenBrainz,
                state: LoginState::On { name: "luna".into() },
            },
            LoginStatus {
                service: LoginService::LastFm,
                state: LoginState::Failed {
                    error: CoreError::new(ErrorCode::Unauthorized, "bad session"),
                },
            },
        ],
    );
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, t!("settings.login.failed", error = "bad session")));
    assert!(
        element(cx, "lastfm-login").is_some(),
        "a failed sign-in can be tried again"
    );

    set_logins(
        &engine,
        vec![
            LoginStatus {
                service: LoginService::ListenBrainz,
                state: LoginState::On { name: "luna".into() },
            },
            LoginStatus {
                service: LoginService::LastFm,
                state: LoginState::On { name: "mira".into() },
            },
        ],
    );
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, t!("settings.login.on", name = "mira")));
    click(cx, "lastfm-logout");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Logout {
            service: LoginService::LastFm,
        }))
    );
}

#[gpui_kit::test]
fn plugins_are_switched_and_set_up(cx: &mut TestAppContext) {
    let option = |key: &str, kind, value: &str| PluginOption {
        key: key.into(),
        label: format!("The {key}"),
        help: String::new(),
        kind,
        value: value.into(),
        kept: false,
    };
    let plugin = |id: &str, on, state, options| PluginStatus {
        id: id.into(),
        name: format!("Radio {id}"),
        description: "Songs for a test".into(),
        version: "1.0".into(),
        author: "Nobody".into(),
        icon: "music-note".into(),
        on,
        state,
        page: None,
        reaches: None,
        options,
    };
    let engine = FakeEngine::new();
    let options = vec![
        option("loud", PluginOptionKind::Switch, "false"),
        option("name", PluginOptionKind::Text, "Lantern"),
    ];
    let message = "it has no wire".to_owned();
    engine.set_sources(SourcesSlice {
        plugins: vec![
            PluginStatus {
                reaches: Some(vec!["api.example.com".into(), "*.example.net".into()]),
                ..plugin("one", false, PluginState::Off, options)
            },
            plugin("two", true, PluginState::Failed { message }, Vec::new()),
        ],
        plugin_folder: Some("plugins".into()),
        ..Default::default()
    });
    let cx = open(cx, engine.clone());
    click(cx, "settings-page-plugins");
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, "Radio one") && labelled(&shown, "Songs for a test"));
    let hosts = "api.example.com, *.example.net";
    assert!(labelled(&shown, t!("settings.plugins.reaches", hosts = hosts)));
    assert!(
        labelled(&shown, t!("settings.plugins.program")),
        "the other one is a program"
    );
    assert!(labelled(
        &shown,
        t!("settings.plugins.failed", message = "it has no wire")
    ));
    let changes = || -> Vec<PluginChange> {
        let intents = engine.intents().into_iter();
        intents
            .filter_map(|intent| match intent {
                Intent::Source(SourceIntent::Plugin { change }) => Some(change),
                _ => None,
            })
            .collect()
    };

    click(cx, ("plugin-switch-slot", 0_usize));
    let on = PluginChange::Toggle {
        id: "one".into(),
        on: true,
    };
    assert_eq!(changes(), [on]);
    assert!(
        !labelled(&tree_nodes(cx), "The name"),
        "its settings are closed at first"
    );
    click(cx, ("plugin-settings", 0_usize));
    assert!(labelled(&tree_nodes(cx), "The name"));
    click(cx, ("plugin-again", 1_usize));
    assert_eq!(changes().last(), Some(&PluginChange::Reload));
}

#[gpui_kit::test]
fn desktop_updates_respect_offline_mode_and_private_opt_in(cx: &mut TestAppContext) {
    use au_ui_shell::settings::updates::{AUTO, PRIVATE, Status, Updates};
    let engine = FakeEngine::new();
    let (report, status) = tokio::sync::watch::channel(Arc::new(Status::Idle));
    let (check, mut requests) = tokio::sync::mpsc::channel(1);
    cx.update(|cx| {
        cx.set_global(Updates {
            status,
            check,
            restart: Default::default(),
        })
    });
    let cx = open(cx, engine.clone());
    click(cx, "settings-page-about");
    assert_eq!(checked(cx, AUTO), Some(true));
    assert_eq!(checked(cx, PRIVATE), Some(false));
    click(cx, "update-check");
    assert!(requests.try_recv().is_ok());
    report.send_replace(Arc::new(Status::Current));
    frame(cx);
    assert!(labelled(&tree_nodes(cx), t!("settings.update.current")));
    report.send_replace(Arc::new(Status::NoStableRelease));
    frame(cx);
    assert!(labelled(&tree_nodes(cx), t!("settings.update.no-stable")));
    assert!(element(cx, "update-releases").is_some());
    engine.set_settings(settings(&[(SettingKey::PrivacyOfflineOnly, json!(true))], Vec::new()));
    frame(cx);
    assert!(labelled(&tree_nodes(cx), t!("settings.update.offline")));
    click(cx, "update-check");
    assert!(requests.try_recv().is_err());
}

#[gpui_kit::test]
fn about_shows_licences(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_system(SystemSlice {
        version: "0.1.0".into(),
        ..SystemSlice::default()
    });
    let cx = open(cx, engine);
    click(cx, "settings-page-about");
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, t!("settings.about.version-label")));
    assert!(labelled(&shown, "0.1.0"));
    assert!(labelled(&shown, "Thunder-Blaze"));
    click(cx, "about-copy");
    let copied = cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
        .unwrap();
    assert_eq!(
        copied,
        format!("Aurestia 0.1.0 ({} · {})", std::env::consts::OS, std::env::consts::ARCH)
    );
    const LICENCES: &str = include_str!("../src/settings/licences.txt");
    for line in LICENCES.lines().map(str::trim_end).filter(|line| !line.is_empty()) {
        assert!(labelled(&shown, line), "the licence line {line:?} is shown");
    }
    assert!(LICENCES.contains("480 Design"));
    assert!(LICENCES.contains("GPL-3.0-only"));
}

#[test]
fn every_setting_appears_once() {
    let mut registry = Registry::default();
    au_ui_shell::register(&mut registry);
    let pages = registry.pages();
    assert_eq!(pages.len(), 10, "one more or less is a decision");
    let mut seen: BTreeMap<SettingKey, usize> = BTreeMap::new();
    for page in pages {
        assert!(t!(page.title).as_str() != page.title, "page {} has a title", page.id);
        assert!(!page.rows.is_empty(), "{} has rows", page.id);
        for row in &page.rows {
            assert!(
                t!(row.label).as_str() != row.label,
                "row label {} has a text",
                row.label
            );
            // Without one, a view of its own gets the whole width.
            let explained = if row.help.is_empty() {
                matches!(row.control, Control::Custom(_))
            } else {
                t!(row.help).as_str() != row.help
            };
            assert!(explained, "row help {} has a text", row.help);
            if let Control::Key(key) = &row.control {
                *seen.entry(key.clone()).or_default() += 1;
            }
        }
    }
    // The open UI namespace has no entries in SettingKey::ALL. Check every
    // declared animation preference exactly once before checking core keys.
    for category in au_ui_kit::motion::Category::ALL {
        assert_eq!(seen.remove(&category.key()), Some(1), "{category:?}");
    }
    for name in [
        au_ui_kit::backdrop::BLUR_SETTING,
        au_ui_kit::GRADIENT_SETTING,
        "appearance.colorStyle",
        au_ui_kit::cover::MEMORY_SETTING,
        "sidebar.details",
        SettingsSlice::PREFER_ONLINE_LYRICS,
        #[cfg(windows)]
        SettingsSlice::LIGHTWEIGHT_TRAY,
        #[cfg(not(any(target_family = "wasm", target_os = "android")))]
        SettingsSlice::SONG_MEMORY,
        #[cfg(not(any(target_family = "wasm", target_os = "android")))]
        SettingsSlice::DATA_SAVER,
    ] {
        assert_eq!(seen.remove(&SettingKey::Ui(name.into())), Some(1), "{name}");
    }
    let left_out = |key: &SettingKey| -> Option<&'static str> {
        match key {
            SettingKey::PlaybackDsp => Some("the Sound page (UIX-24) draws its own control"),
            SettingKey::HomeShowOnStart => Some("the Lobby and widgets page (HOM-16) draws it"),
            SettingKey::ConnectRelay | SettingKey::ConnectDeviceName => Some("the Connect page (CON-08) draws it"),
            SettingKey::Ui(_) => Some("screen memory kept by the screens, not a user setting"),
            _ => None,
        }
    };
    for (key, count) in &seen {
        assert_eq!(*count, 1, "{key} appears {count} times");
        assert!(SettingKey::ALL.contains(key), "{key} is not a setting key");
        assert!(left_out(key).is_none(), "{key} is both shown and left out");
    }
    for key in SettingKey::ALL {
        if !seen.contains_key(key) {
            assert!(
                left_out(key).is_some(),
                "{key} is neither shown nor left out with a reason"
            );
        }
    }
    let open = SettingKey::Ui("window".into());
    assert!(!seen.contains_key(&open));
    assert!(left_out(&open).is_some());
}

#[test]
fn settings_looks_right() {
    au_ui_kit::testing::shot_after(
        // About includes the host OS and architecture in the version line.
        if cfg!(target_os = "linux") {
            "settings/updates-linux"
        } else {
            "settings/updates"
        },
        DESKTOP,
        ThemeMode::Dark,
        |window, cx| {
            use au_ui_shell::settings::updates::{Status, Updates};
            let (_, status) = tokio::sync::watch::channel(Arc::new(Status::NoStableRelease));
            let (check, _) = tokio::sync::mpsc::channel(1);
            cx.set_global(Updates {
                status,
                check,
                restart: Default::default(),
            });
            let engine = FakeEngine::new();
            engine.set_system(SystemSlice {
                // Use a stable fixture so a workspace version bump doesn't invalidate the image.
                version: "0.0.4".into(),
                ..Default::default()
            });
            picture(window, cx, engine)
        },
        |window, cx| window.click("settings-page-about", cx),
    );
    au_ui_kit::testing::shot_after(
        "settings/animations",
        DESKTOP,
        ThemeMode::Dark,
        |window, cx| picture(window, cx, FakeEngine::new()),
        |window, cx| {
            window.click("settings-page-animations", cx);
        },
    );
    shot(
        if cfg!(target_os = "linux") {
            "settings/settings-compact-linux"
        } else {
            "settings/settings-compact"
        },
        gpui_kit::size(gpui_kit::px(390.), gpui_kit::px(844.)),
        ThemeMode::Dark,
        |window, cx| {
            let engine = FakeEngine::new();
            engine.set_settings(settings(&[(SettingKey::PlaybackAutoplay, json!(false))], Vec::new()));
            picture(window, cx, engine)
        },
    );
    for (name, mode) in [("dark", ThemeMode::Dark), ("light", ThemeMode::Light)] {
        let shot_name = format!("settings/settings-{name}");
        shot(&shot_name, DESKTOP, mode, move |window, cx| {
            let engine = FakeEngine::new();
            engine.set_settings(settings(&[(SettingKey::PlaybackAutoplay, json!(false))], Vec::new()));
            picture(window, cx, engine)
        });
    }
}

#[gpui_kit::test]
fn appearance_edits_the_global_style_and_resets_past_legacy_preferences(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_settings(settings(
        &[(SettingKey::Ui("visualizer".into()), json!({"colorStyle":"tonal"}))],
        vec![],
    ));
    let cx = open(cx, engine.clone());
    click(cx, "settings-page-appearance");
    click(cx, "settings-search");
    cx.simulate_input("colour style");
    frame(cx);
    click(cx, "choices-ui.appearance.colorStyle");
    cx.simulate_keystrokes("down down enter");
    frame(cx);
    let key = SettingKey::Ui("appearance.colorStyle".into());
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: key.clone(),
            value: json!("expressive"),
        }))
    );
    click(cx, "reset-ui.appearance.colorStyle");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key,
            value: json!("vibrant"),
        }))
    );
}

#[gpui_kit::test]
fn appearance_opens_lobbies(cx: &mut TestAppContext) {
    let cx = open(cx, FakeEngine::new());
    click(cx, "settings-page-appearance");
    click(cx, "settings-lobbies");
    assert_eq!(
        cx.update(|_, cx| UiCx::shared(cx).expect("shared UI").nav.current(cx).kind),
        RouteKind::Customise
    );
}

#[gpui_kit::test]
fn quality_dropdown_uses_the_stored_quality_value(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let cx = open(cx, engine.clone());
    click(cx, "choices-playback.quality.wifi");
    cx.simulate_keystrokes("down enter");
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: SettingKey::PlaybackQualityWifi,
            value: serde_json::to_value(Quality::Kbps320).expect("a quality"),
        }))
    );
}

#[gpui_kit::test]
fn dictionaries_require_use_and_allow_offline_errors_to_be_dismissed(cx: &mut TestAppContext) {
    use au_contracts::error::ErrorCode;
    use au_contracts::library::DictionaryAction;
    let selected = std::rc::Rc::new(std::cell::Cell::new(None));
    cx.update(|cx| {
        let status = selected.clone();
        let request = selected.clone();
        au_ui_shell::settings::dictionaries::init(
            false,
            move || ([true, false], status.get()),
            move |i, action| {
                let result = match action {
                    DictionaryAction::Install => Err(ErrorCode::Offline),
                    DictionaryAction::Use => {
                        request.set(Some(i));
                        Ok(())
                    }
                    DictionaryAction::TurnOff => {
                        request.set(None);
                        Ok(())
                    }
                    _ => panic!("unexpected dictionary action"),
                };
                Box::pin(async move { result })
            },
            cx,
        );
    });
    let view = open(cx, FakeEngine::new());
    click(view, "settings-page-lyrics");
    view.simulate_resize(size(px(1240.), px(1400.)));
    frame(view);
    assert_eq!(selected.get(), None);
    click(view, "dictionary-0-Use");
    assert_eq!(selected.get(), Some(0));
    click(view, "dictionary-0-TurnOff");
    click(view, "dictionary-1-Install");
    assert_eq!(selected.get(), None);
    assert!(element(view, "dictionary-dismiss").is_some());
    click(view, "dictionary-dismiss");
    assert!(element(view, "dictionary-dismiss").is_none());
    click(view, "dictionary-1-install-use");
    assert_eq!(selected.get(), None, "a failed installation must not activate");
    assert!(element(view, "dictionary-dismiss").is_some());
}

#[gpui_kit::test]
fn only_an_explicit_install_and_use_activates_the_dictionary(cx: &mut TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;

    use au_contracts::library::DictionaryAction;

    let state = Rc::new(Cell::new(([false; 2], None)));
    cx.update(|cx| {
        let status = state.clone();
        let request = state.clone();
        au_ui_shell::settings::dictionaries::init(
            true,
            move || status.get(),
            move |i, action| {
                let (mut installed, mut selected) = request.get();
                match action {
                    DictionaryAction::Install => installed[i] = true,
                    DictionaryAction::Use => {
                        assert!(installed[i]);
                        selected = Some(i);
                    }
                    _ => panic!("unexpected action"),
                }
                request.set((installed, selected));
                Box::pin(async { Ok(()) })
            },
            cx,
        );
    });
    let view = open(cx, FakeEngine::new());
    click(view, "settings-page-lyrics");
    view.simulate_resize(size(px(1240.), px(1400.)));
    frame(view);
    assert_eq!(state.get(), ([false; 2], None));
    click(view, "dictionary-1-Install");
    assert_eq!(state.get(), ([false, true], None));
    click(view, "dictionary-0-install-use");
    assert_eq!(state.get(), ([true; 2], Some(0)));
    assert!(element(view, "dictionary-0-TurnOff").is_some());
    assert!(element(view, "dictionary-1-Use").is_some());
}

#[gpui_kit::test]
fn cancelling_install_and_use_ignores_late_success(cx: &mut TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;

    use au_contracts::library::DictionaryAction;

    let installed = Rc::new(Cell::new(false));
    let (finish, pending) = tokio::sync::oneshot::channel::<Result<(), ErrorCode>>();
    cx.update(|cx| {
        let status = installed.clone();
        let pending = Cell::new(Some(pending));
        au_ui_shell::settings::dictionaries::init(
            false,
            move || ([status.get(), false], None),
            move |_, action| match action {
                DictionaryAction::Install => {
                    let pending = pending.take().expect("one install");
                    Box::pin(async move { pending.await.expect("install finished") })
                }
                DictionaryAction::Cancel => Box::pin(async { Ok(()) }),
                _ => panic!("cancelled install must not activate"),
            },
            cx,
        );
    });
    let view = open(cx, FakeEngine::new());
    click(view, "settings-page-lyrics");
    click(view, "dictionary-0-install-use");
    assert!(element(view, "settings-dictionary-progress").is_some());
    click(view, "dictionary-0-Cancel");
    installed.set(true);
    finish.send(Ok(())).expect("deliver the late result");
    frame(view);
    assert!(element(view, "dictionary-0-Use").is_some());
}

#[gpui_kit::test]
fn catalog_shortcut_loads_without_installing(cx: &mut TestAppContext) {
    use au_contracts::engine::{CatalogPlugin, PluginCatalog, Query, QueryResult};
    let engine = FakeEngine::new();
    engine.set_sources(SourcesSlice {
        plugin_folder: Some("plugins".into()),
        ..Default::default()
    });
    let repository = "E31n/Aurestia-Plugins".to_string();
    let query = Query::PluginCatalog {
        repository: repository.clone(),
    };
    engine.answer(
        query.clone(),
        QueryResult::PluginCatalog(PluginCatalog {
            repository,
            version: "1.2.0".into(),
            digest: "a".repeat(64),
            plugins: vec![CatalogPlugin {
                id: "radio".into(),
                title: "Test radio".into(),
                description: "Local fixture".into(),
                version: "1.0.0".into(),
                author: "Studio".into(),
                asset: "radio.zip".into(),
                hosts: vec!["example.org".into()],
                sha256: "b".repeat(64),
            }],
        }),
    );
    let cx = open(cx, engine.clone());
    click(cx, "settings-page-plugins");
    assert!(!engine.asked().contains(&query));
    click(cx, ("plugins-open", 0usize));
    frame(cx);
    assert!(engine.asked().contains(&query));
    assert!(labelled(&tree_nodes(cx), "Test radio"));
    click(cx, ("catalog-switch-slot", 0usize));
    assert!(!engine.intents().iter().any(|i| matches!(
        i,
        Intent::Source(SourceIntent::Plugin {
            change: PluginChange::Install { .. }
        })
    )));
    cx.simulate_keystrokes("escape");
    frame(cx);
    assert!(labelled(&tree_nodes(cx), "Test radio"));
}

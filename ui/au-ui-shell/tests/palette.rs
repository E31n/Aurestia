//! Keyboard paths through the shell, including the focused text input in a dialog.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::engine::{
    HomeIntent, HomeSlice, Intent, PlaybackIntent, Query, QueryResult, SearchHits, SettingKey, SettingsIntent,
    SettingsSlice,
};
use au_contracts::home::PresetSummary;
use au_contracts::ids::{ArtistId, PlaylistId, PresetId};
use au_contracts::model::{Artist, Playlist, PlaylistKind, SyncState};
use au_contracts::nav::RouteKind;
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::controls::{field, field_state};
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Command, Nav, Registry, UiCx, home, set_theme, t};
use au_ui_shell::window::Shell;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Focusable as _, Keystroke, ParentElement as _, TestAppContext, VisualTestContext};
use serde_json::json;

fn open(cx: &mut TestAppContext) -> (Arc<FakeEngine>, Nav, &mut VisualTestContext) {
    let engine = FakeEngine::new();
    let nav = cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
        Nav::new(home(), cx)
    });
    let ui = UiCx {
        engine: engine.clone(),
        nav: nav.clone(),
    };
    let (_, cx) = cx.add_window_view(move |window, cx| {
        ui.share(cx);
        let mut reg = Registry::default();
        au_ui_shell::register(&mut reg);
        reg.command(Command {
            id: "test-stop",
            title: "shell.nav-library",
            section: "test",
            keys: &["ctrl-g", "ctrl-y"],
            widgets: None,
            run: |ui, _| ui.engine.dispatch(Intent::Playback(PlaybackIntent::Stop)),
        });
        let shell = cx.new(|_| Shell::new(ui, reg));
        Root::new(shell, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    draw(cx);
    (engine, nav, cx)
}

// Draw exactly one frame, without driving the executor that delivers library answers.
fn draw(cx: &mut VisualTestContext) -> String {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        window.debug_a11y_tree_json().expect("accessibility tree")
    })
}

fn keys(cx: &mut VisualTestContext, strokes: &str) -> String {
    cx.simulate_keystrokes(strokes);
    draw(cx)
}

fn search(cx: &mut VisualTestContext, text: &str) -> String {
    keys(cx, "ctrl-k");
    cx.simulate_input(text);
    draw(cx)
}

fn answer(engine: &FakeEngine, text: &str, name: &str) {
    engine.answer(
        Query::Search {
            text: text.into(),
            limit: 8,
        },
        QueryResult::Search(SearchHits {
            artists: vec![Artist {
                id: ArtistId(7),
                name: name.into(),
                album_count: 1,
                track_count: 2,
                cover: None,
            }],
            playlists: vec![Playlist {
                id: PlaylistId(8),
                name: "Play later".into(),
                kind: PlaylistKind::Manual,
                track_count: 3,
                duration_ms: 0,
                cover: None,
                source: None,
                sync: SyncState::LocalOnly,
                updated_at: 0,
                rules: None,
            }],
            ..SearchHits::default()
        }),
    );
}

fn playback(engine: &FakeEngine) -> Vec<PlaybackIntent> {
    engine
        .intents()
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::Playback(action) => Some(action),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
fn arrows_follow_the_current_seek_step(cx: &mut TestAppContext) {
    let (engine, _, cx) = open(cx);
    let mut expected = Vec::new();
    for (seconds, step) in [(10, 10_000), (30, 30_000), (5, 5_000), (15, 5_000)] {
        engine.set_settings(SettingsSlice {
            values: Arc::new([(SettingKey::PlaybackSeekStep, json!(seconds))].into()),
            ..SettingsSlice::default()
        });
        keys(cx, "left right");
        expected.push(PlaybackIntent::SeekBy { delta_ms: -step });
        expected.push(PlaybackIntent::SeekBy { delta_ms: step });
        assert_eq!(playback(&engine), expected);
    }
}

#[gpui_kit::test]
fn first_results_within_a_frame(cx: &mut TestAppContext) {
    let (engine, _, cx) = open(cx);
    answer(&engine, "play", "Play Quartet");
    answer(&engine, "pla", "Old result");
    keys(cx, "ctrl-k");
    for key in ["p", "l", "a", "y"] {
        cx.update(|window, cx| window.dispatch_keystroke(Keystroke::parse(key).expect("letter"), cx));
    }
    let local = draw(cx);
    assert!(local.contains("Play or pause"));
    assert!(local.contains("Playback"));
    assert!(!local.contains("Play Quartet"));
    cx.run_until_parked();
    // Scroll past the local matches to the last library group.
    let results = keys(cx, "ctrl-end");
    assert!(!results.contains("Old result"));
    assert!(results.contains("Play Quartet"));
}

#[gpui_kit::test]
fn prefixes(cx: &mut TestAppContext) {
    let (engine, nav, cx) = open(cx);
    answer(&engine, "play", "Play Quartet");
    let commands = search(cx, ">play");
    assert!(commands.contains("Play or pause"));
    assert!(!commands.contains("Autoplay"));
    keys(cx, "escape");
    let settings = search(cx, ":autoplay");
    assert!(settings.contains("Autoplay"));
    assert!(!settings.contains("Play or pause"));
    assert!(engine.asked().iter().all(|q| !matches!(q, Query::Search { .. })));
    keys(cx, "enter");
    assert_eq!(cx.update(|_, cx| nav.current(cx).kind), RouteKind::Settings);
    assert!(draw(cx).contains(
        "Start an empty queue with Play and continue with random songs outside the queue until all have played."
    ));
    let artists = search(cx, "@play");
    assert!(artists.contains("Play Quartet"));
    assert!(!artists.contains("Play later"));
    keys(cx, "enter");
    let route = cx.update(|_, cx| nav.current(cx));
    assert_eq!((route.kind, route.id), (RouteKind::Artist, Some(7)));
    let playlists = search(cx, "#play");
    assert!(playlists.contains("Play later"));
    assert!(!playlists.contains("Play Quartet"));
    keys(cx, "enter");
    let route = cx.update(|_, cx| nav.current(cx));
    assert_eq!((route.kind, route.id), (RouteKind::Playlist, Some(8)));
}

#[gpui_kit::test]
fn presets_and_navigation(cx: &mut TestAppContext) {
    let (engine, nav, cx) = open(cx);
    engine.set_home(HomeSlice {
        presets: vec![PresetSummary {
            id: PresetId(5),
            name: "Sunlit terrace".into(),
            builtin: false,
            active: false,
            skin: "sunlit".into(),
        }],
        ..HomeSlice::default()
    });
    assert!(search(cx, "sunlit").contains("Sunlit terrace"));
    keys(cx, "enter");
    assert!(
        engine
            .intents()
            .contains(&Intent::Home(HomeIntent::Apply { preset: PresetId(5) }))
    );
    keys(cx, "ctrl-f");
    assert_eq!(cx.update(|_, cx| nav.current(cx).kind), RouteKind::Search);
    keys(cx, "ctrl-l");
    assert_eq!(cx.update(|_, cx| nav.current(cx).kind), RouteKind::Home);
}

#[gpui_kit::test]
fn recent_first_when_empty(cx: &mut TestAppContext) {
    let (engine, _, cx) = open(cx);
    search(cx, ">previous");
    keys(cx, "enter");
    search(cx, ">next");
    keys(cx, "enter");
    assert!(keys(cx, "ctrl-k").contains("Recent"));
    keys(cx, "enter");
    keys(cx, "ctrl-k");
    keys(cx, "down enter");
    assert_eq!(
        playback(&engine),
        vec![
            PlaybackIntent::Previous,
            PlaybackIntent::Next,
            PlaybackIntent::Next,
            PlaybackIntent::Previous,
        ]
    );
}

fn edits(engine: &FakeEngine) -> Vec<SettingsIntent> {
    engine
        .intents()
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::Settings(change)
                if matches!(&change,
                    SettingsIntent::Set { key: SettingKey::Ui(name), .. }
                    | SettingsIntent::Reset { key: SettingKey::Ui(name) } if name == "shortcuts"
                ) =>
            {
                Some(change)
            }
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
fn shortcuts_can_be_changed(cx: &mut TestAppContext) {
    let (engine, _, cx) = open(cx);
    keys(cx, "ctrl-/");
    cx.simulate_input("next");
    let conflict = keys(cx, "enter k");
    assert!(conflict.contains("Previous song"));
    assert!(edits(&engine).is_empty());
    keys(cx, "n");
    let key = SettingKey::Ui("shortcuts".into());
    let value = json!({"next": "n"});
    assert_eq!(
        edits(&engine),
        vec![SettingsIntent::Set {
            key: key.clone(),
            value: value.clone()
        }]
    );
    engine.set_settings(SettingsSlice {
        values: Arc::new([(key.clone(), value)].into()),
        ..SettingsSlice::default()
    });
    keys(cx, "escape");
    keys(cx, "j n");
    assert_eq!(playback(&engine), vec![PlaybackIntent::Next]);
    keys(cx, "ctrl-/");
    cx.simulate_input("next");
    keys(cx, "enter delete");
    assert_eq!(edits(&engine).last(), Some(&SettingsIntent::Reset { key }));
    engine.set_settings(SettingsSlice::default());
    keys(cx, "escape");
    keys(cx, "j");
    assert_eq!(playback(&engine), vec![PlaybackIntent::Next, PlaybackIntent::Next]);
}

#[gpui_kit::test]
fn help_lists_all_shortcuts(cx: &mut TestAppContext) {
    let (engine, _, cx) = open(cx);
    let titles = cx.update(|_, cx| {
        Registry::get(cx)
            .commands()
            .iter()
            .map(|command| t!(command.title).to_string())
            .collect::<Vec<_>>()
    });
    for title in titles {
        keys(cx, "ctrl-/");
        cx.simulate_input(&title.to_lowercase());
        let shown = draw(cx);
        assert!(shown.contains(&title), "{title} is in shortcut help");
        if title == "Library" {
            assert!(shown.contains("Ctrl+G") && shown.contains("Ctrl+Y"));
        }
        keys(cx, "escape");
    }
    keys(cx, "ctrl-y");
    assert_eq!(playback(&engine), vec![PlaybackIntent::Stop]);
}

#[gpui_kit::test]
fn both_entry_points_open_the_shortcut_editor(cx: &mut TestAppContext) {
    let (engine, nav, cx) = open(cx);
    let hint = "Your custom keys take priority in both presets";
    assert!(keys(cx, "ctrl-/").contains(hint));
    cx.simulate_input("lqv");
    assert!(draw(cx).contains("No matching shortcuts"));
    assert_eq!(cx.update(|_, cx| nav.current(cx).kind), RouteKind::Home);
    keys(cx, "escape");
    let commands = search(cx, ">keyboard shortcuts");
    assert!(commands.contains("Keyboard shortcuts") && !commands.contains(hint));
    let panel = keys(cx, "enter");
    assert!(panel.contains(hint) && panel.contains("Normal") && panel.contains("Vim"));
    keys(cx, "escape");
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(engine.asked().iter().all(|q| !matches!(q, Query::Search { .. })));
}

#[gpui_kit::test]
fn vim_and_normal_switch_defaults_without_replacing_custom_keys(cx: &mut TestAppContext) {
    let (engine, nav, cx) = open(cx);
    let preset = SettingKey::Ui("shortcuts.preset".into());
    let mut settings = SettingsSlice::default();
    Arc::make_mut(&mut settings.values).insert(
        SettingKey::Ui("shortcuts".into()),
        json!({"mute": "k", "player.toggle-lyrics": ""}),
    );
    engine.set_settings(settings.clone());
    keys(cx, "ctrl-/");
    cx.update(|window, cx| window.click("shortcut-vim", cx));
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: preset.clone(),
            value: json!("vim"),
        }))
    );
    Arc::make_mut(&mut settings.values).insert(preset.clone(), json!("vim"));
    engine.set_settings(settings.clone());
    cx.run_until_parked();
    assert!(draw(cx).contains("Vim preset applied"));
    keys(cx, "escape");
    keys(cx, "n shift-n j k l");
    assert!(matches!(
        playback(&engine).as_slice(),
        [
            PlaybackIntent::Next,
            PlaybackIntent::Previous,
            PlaybackIntent::SetVolume { .. },
            PlaybackIntent::SetMuted { on: true }
        ]
    ));
    assert_eq!(cx.update(|_, cx| nav.current(cx).kind), RouteKind::Home);
    keys(cx, "/");
    assert_eq!(cx.update(|_, cx| nav.current(cx).kind), RouteKind::Search);
    keys(cx, "ctrl-/");
    cx.simulate_input("command palette");
    assert!(keys(cx, "enter n").contains("Already used by"));
    keys(cx, "escape");
    cx.update(|window, cx| window.click("shortcut-normal", cx));
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Reset { key: preset.clone() }))
    );
    Arc::make_mut(&mut settings.values).remove(&preset);
    engine.set_settings(settings);
    cx.run_until_parked();
    keys(cx, "escape");
    keys(cx, "j l");
    assert_eq!(playback(&engine).last(), Some(&PlaybackIntent::Next));
    assert_eq!(cx.update(|_, cx| nav.current(cx).kind), RouteKind::Search);
    assert!(edits(&engine).is_empty());
}

#[gpui_kit::test]
fn outside_now_playing_panel_keys_follow_the_effective_map(cx: &mut TestAppContext) {
    let (engine, nav, cx) = open(cx);
    for (stroke, target) in [
        ("l", RouteKind::Lyrics),
        ("q", RouteKind::Queue),
        ("v", RouteKind::Visualizer),
        ("l", RouteKind::Lyrics),
    ] {
        keys(cx, stroke);
        assert_eq!(cx.update(|_, cx| nav.current(cx).kind), target);
    }
    engine.set_settings(SettingsSlice {
        values: Arc::new(
            [(
                SettingKey::Ui("shortcuts".into()),
                json!({"player.toggle-lyrics": "z", "player.toggle-queue": "", "mute": "v"}),
            )]
            .into(),
        ),
        ..SettingsSlice::default()
    });
    keys(cx, "ctrl-l l q v 1 2 3 4");
    assert_eq!(cx.update(|_, cx| nav.current(cx).kind), RouteKind::Home);
    assert_eq!(playback(&engine), vec![PlaybackIntent::SetMuted { on: true }]);
    keys(cx, "z");
    assert_eq!(cx.update(|_, cx| nav.current(cx).kind), RouteKind::Lyrics);
}

#[gpui_kit::test]
fn text_fields_win(cx: &mut TestAppContext) {
    let (engine, _, cx) = open(cx);
    let input = cx.update(|window, cx| {
        let input = field_state("Type here", window, cx);
        let view = input.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.entrance(DialogEntrance::None).child(field(&view, "Type here"))
        });
        input.focus_handle(cx).focus(window, cx);
        input
    });
    draw(cx);
    keys(cx, "j k l m space");
    assert_eq!(cx.update(|_, cx| input.read(cx).value().to_string()), "jklm ");
    assert!(playback(&engine).is_empty());
    cx.update(|window, cx| window.close_dialog(cx));
    draw(cx);
    let lyrics = cx.update(|window, cx| {
        let state = cx.new(|cx| TextareaState::new(window, cx).rows(3));
        let view = state.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .entrance(DialogEntrance::None)
                .child(Textarea::new(&view).aria_label("Lyrics"))
        });
        state.update(cx, |state, cx| state.focus(window, cx));
        state
    });
    draw(cx);
    keys(cx, "j space m");
    assert_eq!(cx.update(|_, cx| lyrics.read(cx).value().to_string()), "j m");
    assert!(playback(&engine).is_empty());
    cx.update(|window, cx| window.close_dialog(cx));
    draw(cx);
    let before = cx.update(|window, cx| {
        window.focus_next(cx);
        window.focused(cx).expect("focusable shell control")
    });
    draw(cx);
    search(cx, "jklm");
    keys(cx, "escape");
    assert!(cx.update(|window, _| before.is_focused(window)));
    assert!(playback(&engine).is_empty());
    // Escape restored keyboard focus to a button. Space belongs to that
    // control until focus returns to the page.
    keys(cx, "space");
    assert!(playback(&engine).is_empty());
    cx.update(|window, cx| window.blur(cx));
    draw(cx);
    keys(cx, "j k space left right m");
    assert_eq!(
        playback(&engine),
        vec![
            PlaybackIntent::Next,
            PlaybackIntent::Previous,
            PlaybackIntent::Toggle,
            PlaybackIntent::SeekBy { delta_ms: -5000 },
            PlaybackIntent::SeekBy { delta_ms: 5000 },
            PlaybackIntent::SetMuted { on: true },
        ]
    );
}

#[gpui_kit::test]
fn lobbies_opens_the_editor_from_the_palette(cx: &mut TestAppContext) {
    let (_, nav, cx) = open(cx);
    search(cx, ">Lobbies");
    keys(cx, "enter");
    assert_eq!(cx.update(|_, cx| nav.current(cx).kind), RouteKind::Customise);
}

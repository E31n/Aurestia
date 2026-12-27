//! The kit, used the way a screen uses it.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

#[path = "../examples/gallery/view.rs"]
mod gallery;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use au_contracts::engine::{EngineApi, Intent, PlayStatus, PlaybackIntent, PlaybackSlice, ThemeSlice};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::{ThemeMode, ThemeTokens};
use au_contracts::widget::Permission;
use au_testkit::FakeEngine;
use au_ui_kit::controls::{SliderEvent, SliderState, slider, slider_state};
use au_ui_kit::motion::{Category, Preferences, Preset, spring};
use au_ui_kit::testing::{self, DESKTOP, draw, shot, theme};
use au_ui_kit::{
    BLEND, Command, LONGEST, Nav, Playhead, Refused, Registry, SettingsPage, Tokens, UiCx, colour, follow, home,
    set_theme, t,
};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    App, AppContext, Background, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement, Render,
    ScrollHandle, Styled, Subscription, TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use serde_json::Value;

use gallery::Gallery;

/// The theme of a song with a cover of its own.
fn moving(mode: ThemeMode) -> ThemeSlice {
    ThemeSlice {
        reduce_motion: false,
        ..theme(mode)
    }
}

/// A window with one view, in the dark colours.
fn open<V: Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> (Entity<V>, &mut VisualTestContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&moving(ThemeMode::Dark), cx);
    });
    cx.executor().advance_clock(BLEND * 2);
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let built = build(window, cx);
        view = Some(built.clone());
        Root::new(built, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    frame(cx);
    (view.expect("the window has a view"), cx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

/// How many messages the kit writes into the log meanwhile.
fn logged(run: impl FnOnce()) -> usize {
    struct Count(Arc<AtomicUsize>);

    impl tracing::Subscriber for Count {
        fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
            metadata.target().starts_with("au_ui_kit")
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, _: &tracing::Event<'_>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    let count = Arc::new(AtomicUsize::new(0));
    tracing::subscriber::with_default(Count(count.clone()), run);
    count.load(Ordering::Relaxed)
}

fn ui(cx: &mut App) -> UiCx {
    UiCx {
        engine: FakeEngine::new(),
        nav: Nav::new(home(), cx),
    }
}

#[gpui_kit::test]
fn theme_change_repaints_without_state_loss(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx, Gallery::new);
    cx.update(|window, cx| {
        gallery.update(cx, |gallery, cx| {
            gallery.gapless = false;
            gallery.repeat = 2;
            gallery
                .volume
                .update(cx, |volume, cx| volume.set_value(25.0, window, cx));
            gallery
                .name
                .update(cx, |name, cx| name.set_value("Morning", window, cx));
            cx.notify();
        });
    });
    frame(cx);
    let light = theme(ThemeMode::Light);
    let shows = |cx: &mut VisualTestContext, tokens: &ThemeTokens| {
        let background: Background = colour(tokens.background).into();
        cx.update(|window, _| window.painted_quads().iter().any(|quad| quad.background == background))
    };
    assert!(shows(cx, &theme(ThemeMode::Dark).tokens));
    assert!(!shows(cx, &light.tokens));

    cx.update(|_, cx| set_theme(&moving(ThemeMode::Light), cx));
    cx.executor().advance_clock(BLEND * 2);
    // Nobody asks for a frame here. The change of the colours has to do that.
    cx.run_until_parked();

    assert!(shows(cx, &light.tokens), "the window still has the old colours");
    cx.read(|cx| {
        let gallery = gallery.read(cx);
        assert_eq!((gallery.gapless, gallery.repeat), (false, 2));
        assert_eq!(gallery.volume.read(cx).value().end(), 25.0);
        assert_eq!(gallery.name.read(cx).value(), "Morning");
    });
}

#[gpui_kit::test]
fn theme_crossfade(cx: &mut TestAppContext) {
    cx.update(au_ui_kit::init);
    let shown = |cx: &TestAppContext| cx.read(|cx| *Tokens::get(cx));
    let [dark, light] = [ThemeMode::Dark, ThemeMode::Light].map(|mode| {
        let mut tokens = Tokens::from(&*theme(mode).tokens);
        // Without contrast the lines have no colour.
        tokens.border.a = 0.0;
        tokens
    });
    let red = |tokens: &Tokens| gpui_kit::Rgba::from(tokens.background).r;

    cx.update(|cx| set_theme(&moving(ThemeMode::Dark), cx));
    cx.executor().advance_clock(BLEND * 2);
    cx.run_until_parked();
    assert_eq!(shown(cx), dark);

    cx.update(|cx| set_theme(&moving(ThemeMode::Light), cx));
    assert_eq!(shown(cx), dark, "it begins where it was");
    let mut before = red(&dark);
    for _ in 0..4 {
        cx.executor().advance_clock(BLEND / 5);
        cx.run_until_parked();
        let now = red(&shown(cx));
        assert!(now > before && now < red(&light), "{before} then {now}");
        before = now;
    }
    // One step more than the last fifth: the colours change every 16 ms.
    cx.executor().advance_clock(BLEND / 5 + Duration::from_millis(16));
    cx.run_until_parked();
    assert_eq!(shown(cx), light, "after 400 ms it is there");

    // The next album comes while the last one still blends in: on from there, without a jump.
    cx.update(|cx| set_theme(&moving(ThemeMode::Dark), cx));
    cx.executor().advance_clock(BLEND / 2);
    cx.run_until_parked();
    let half = red(&shown(cx));
    cx.update(|cx| set_theme(&moving(ThemeMode::Light), cx));
    assert_eq!(red(&shown(cx)), half);
    cx.executor().advance_clock(BLEND * 2);
    cx.run_until_parked();
    assert_eq!(shown(cx), light);

    cx.update(|cx| set_theme(&theme(ThemeMode::Dark), cx));
    assert_eq!(shown(cx), dark, "with less motion it is there at once");
}

#[gpui_kit::test]
fn disabling_theme_motion_finishes_only_the_current_blend(cx: &mut TestAppContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        cx.set_reduce_motion(false);
        set_theme(&moving(ThemeMode::Light), cx);
    });
    cx.executor().advance_clock(BLEND / 2);
    cx.run_until_parked();
    cx.update(|cx| {
        let goal = colour(theme(ThemeMode::Light).tokens.background);
        assert_ne!(Tokens::get(cx).background, goal);
        let settings = au_contracts::engine::SettingsSlice {
            values: Arc::new([(Category::Theme.key(), false.into())].into()),
            logins: Vec::new(),
        };
        Preferences::from(&settings).apply(cx);
        assert_eq!(Tokens::get(cx).background, goal);
        assert!(Category::Controls.enabled(cx));
        set_theme(&moving(ThemeMode::Dark), cx);
        assert_eq!(
            Tokens::get(cx).background,
            colour(theme(ThemeMode::Dark).tokens.background)
        );
        Preferences::default().apply(cx);
        set_theme(&moving(ThemeMode::Light), cx);
        assert_ne!(Tokens::get(cx).background, goal);
    });
}

#[gpui_kit::test]
fn disabling_during_a_blend_finishes_it_and_restores_the_system_flag(cx: &mut TestAppContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        cx.set_reduce_motion(false);
        set_theme(&moving(ThemeMode::Light), cx);
    });
    cx.executor().advance_clock(BLEND / 2);
    cx.run_until_parked();
    cx.update(|cx| {
        let light = theme(ThemeMode::Light);
        let goal = colour(light.tokens.background);
        assert_ne!(Tokens::get(cx).background, goal);
        set_theme(&light, cx);
        assert!(cx.reduce_motion());
        assert_eq!(Tokens::get(cx).background, goal);
        set_theme(&moving(ThemeMode::Light), cx);
        assert!(!cx.reduce_motion());
        cx.set_reduce_motion(true);
        set_theme(&light, cx);
        set_theme(&moving(ThemeMode::Light), cx);
        assert!(cx.reduce_motion(), "the system still asks for less motion");
    });
}

struct OneSlider {
    state: Entity<SliderState>,
    /// The value, and whether that was the end of a change.
    said: Vec<(f32, bool)>,
    _listens: Subscription,
}

impl OneSlider {
    fn new(cx: &mut App) -> Entity<Self> {
        let state = slider_state(0.0, 200.0, 100.0, cx);
        cx.new(|cx| Self {
            _listens: cx.subscribe(&state, |view: &mut Self, _, event, _| {
                view.said.push(match event {
                    SliderEvent::Change(value) => (value.end(), false),
                    SliderEvent::Release(value) => (value.end(), true),
                });
            }),
            state,
            said: Vec::new(),
        })
    }
}

impl Render for OneSlider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(400.0))
            .child(slider(&self.state, "Volume").buffered([(0.0, 0.5)]))
    }
}

#[gpui_kit::test]
fn slider_keyboard_and_drag(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, |_, cx| OneSlider::new(cx));
    let value = |cx: &VisualTestContext| cx.read(|cx| view.read(cx).state.read(cx).value().end());
    let said = |cx: &mut VisualTestContext| view.update(cx, |view, _| std::mem::take(&mut view.said));

    cx.update(|window, cx| window.focus_next(cx));
    frame(cx);
    for (key, expected) in [
        ("right", 102.0),
        ("left", 100.0),
        ("home", 0.0),
        ("end", 200.0),
        ("left", 198.0),
    ] {
        cx.simulate_keystrokes(key);
        assert_eq!(value(cx), expected, "after {key}");
        assert_eq!(said(cx).last(), Some(&(expected, true)), "a key is one whole change");
    }

    // The bar is 400 px long and stands for 200, so a pixel is half a step of the keys.
    let at = |x: f32| point(px(x), px(12.0));
    cx.simulate_mouse_down(at(100.0), MouseButton::Left, Modifiers::default());
    for x in [120.0, 141.0, 173.0] {
        cx.simulate_mouse_move(at(x), MouseButton::Left, Modifiers::default());
    }
    let live = said(cx);
    assert!(live.len() >= 3, "every movement is told: {live:?}");
    assert!(
        live.iter().all(|(_, last)| !last),
        "and none of them is the last: {live:?}"
    );
    cx.simulate_mouse_up(at(173.0), MouseButton::Left, Modifiers::default());
    let end = value(cx);
    assert!((end - 86.5).abs() < 2.0, "{end}");
    assert!((end / 2.0).fract() != 0.0, "a finger does not go in steps: {end}");
    assert_eq!(said(cx), [(end, true)], "letting go is told once");
}

/// Everything a screen reader finds, as role and name.
fn read_out(cx: &mut VisualTestContext) -> Vec<(String, String, Value)> {
    cx.simulate_accessibility_activation();
    frame(cx);
    let tree = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("there is a tree");
    let tree: Value = serde_json::from_str(&tree).expect("it is JSON");
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let nodes = tree["nodes"].as_object().expect("it has nodes").values();
    nodes
        .map(|node| (text(&node["aria"]["role"]), text(&node["aria"]["label"]), node.clone()))
        .collect()
}

#[gpui_kit::test]
fn every_control_has_role_and_label(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, Gallery::new);
    let found = read_out(cx);
    let of = |role: &str| -> BTreeSet<&str> {
        found
            .iter()
            .filter(|(other, ..)| other == role)
            .map(|(_, label, _)| label.as_str())
            .collect()
    };
    for role in [
        "Button",
        "Switch",
        "Slider",
        "Tab",
        "TextInput",
        "Group",
        "CheckBox",
        "MenuItem",
        "Link",
    ] {
        assert!(!of(role).contains(""), "a {role} without a name: {found:#?}");
    }
    let expected = [
        (
            "Button",
            vec![
                "Play all",
                "Not now",
                "Previous song",
                "Like",
                "More",
                "Rock",
                "Choose a folder",
            ],
        ),
        ("Switch", vec!["Gapless", "Exclusive mode"]),
        ("Slider", vec!["Volume", "Time"]),
        ("Group", vec!["Repeat"]),
        ("Tab", vec!["Off", "All", "One"]),
        ("TextInput", vec!["Name"]),
    ];
    for (role, names) in expected {
        for name in names {
            assert!(of(role).contains(name), "no {role} is called {name:?}: {:?}", of(role));
        }
    }
}

#[gpui_kit::test]
fn every_control_can_be_reached_with_the_keyboard(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx, Gallery::new);
    let mut presses = 0;
    for _ in 0..40 {
        cx.update(|window, cx| window.focus_next(cx));
        frame(cx);
        for key in ["enter", "escape"] {
            // A button answers when the key goes up again, and only `press` does both.
            cx.update(|window, cx| window.press(key, cx));
            frame(cx);
        }
        presses = cx.read(|cx| gallery.read(cx).presses);
        if presses > 0 && cx.read(|cx| !gallery.read(cx).rock) {
            break;
        }
    }
    assert_eq!(presses, 1, "the first button");
    assert!(cx.read(|cx| !gallery.read(cx).rock), "the chip");
}

#[test]
fn missing_string_shows_key_and_logs_once() {
    let logs = logged(|| {
        for _ in 0..3 {
            assert_eq!(t!("kit.nobody-wrote-this"), "kit.nobody-wrote-this");
        }
        assert_eq!(t!("nothing.at-all"), "nothing.at-all");
    });
    assert_eq!(logs, 2, "one message for each key");

    let logs = logged(|| {
        assert_eq!(t!("kit.undo"), "Undo");
        assert_eq!(t!("kit.songs", count = 1), "1 song");
        assert_eq!(t!("kit.songs", count = 12), "12 songs");
    });
    assert_eq!(logs, 0);
}

#[test]
fn every_module_registers() {
    let ui = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("all of them lie side by side");
    let read = |path: PathBuf| fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut seen = BTreeSet::new();
    for folder in fs::read_dir(ui).expect("the folder of this crate exists") {
        let source = folder.expect("it can be read").path().join("src");
        if !source.join("lib.rs").exists() {
            continue;
        }
        let lib = read(source.join("lib.rs"));
        let Some((_, register)) = lib.split_once("pub fn register(reg: &mut Registry) {") else {
            continue;
        };
        let mut called: Vec<&str> = register
            .lines()
            .filter_map(|line| line.trim().strip_suffix("::register(reg);"))
            .collect();
        called.sort_unstable();
        let mut modules = Vec::new();
        for module in fs::read_dir(&source).expect("it has a folder of its own") {
            let module = module.expect("it can be read").path();
            if module.join("mod.rs").exists() && read(module.join("mod.rs")).contains("pub fn register(") {
                modules.push(
                    module
                        .file_name()
                        .expect("it has a name")
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        modules.sort_unstable();
        assert_eq!(called, modules, "{}", source.display());
        for line in lib.lines().filter_map(|line| line.strip_prefix("pub mod ")) {
            let module = line.trim_end_matches(';');
            let has_folder = source.join(module).join("mod.rs").exists();
            assert!(
                !has_folder || modules.contains(&module.to_owned()) || module == "controls",
                "{module}"
            );
        }
        seen.insert(source);
    }
    assert_eq!(seen.len(), 5, "{seen:?}");
}

fn command(id: &'static str, section: &'static str, widgets: Option<&'static str>) -> Command {
    Command {
        id,
        title: "kit.more",
        section,
        keys: &[],
        widgets,
        run: |ui, cx| ui.nav.go(library(), cx),
    }
}

fn library() -> Route {
    Route {
        kind: RouteKind::Tracks,
        id: None,
        text: None,
    }
}

#[gpui_kit::test]
fn registry_can_be_asked(cx: &mut TestAppContext) {
    let page = |id, order| SettingsPage {
        id,
        title: "kit.more",
        icon: "settings",
        order,
        rows: Vec::new(),
    };
    let mut registry = Registry::default();
    for (id, section) in [
        ("play", "player"),
        ("scan", "library"),
        ("next", "player"),
        ("import", "library"),
    ] {
        registry.command(command(id, section, None));
    }
    registry.settings(page("sound", 20));
    registry.settings(page("sources", 10));
    registry.settings(page("about", 20));
    let logs = logged(|| {
        registry.command(command("play", "lobby", None));
        registry.settings(page("sound", 1));
    });
    assert_eq!(logs, 2, "what comes second is refused and logged");
    cx.update(|cx| {
        registry.install(cx);
        let registry = Registry::get(cx);
        let commands: Vec<_> = registry
            .commands()
            .iter()
            .map(|command| (command.section, command.id))
            .collect();
        assert_eq!(
            commands,
            [
                ("library", "import"),
                ("library", "scan"),
                ("player", "next"),
                ("player", "play")
            ]
        );
        assert_eq!(
            registry.pages().iter().map(|page| page.id).collect::<Vec<_>>(),
            ["sources", "about", "sound"]
        );
    });
}

#[gpui_kit::test]
fn a_page_that_is_not_there_yet_says_so(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, |window, cx| {
        Registry::default().install(cx);
        let ui = ui(cx);
        let page = Registry::open(library(), &ui, window, cx);
        cx.new(|_| Page(page))
    });
    let found = read_out(cx);
    let tree = format!("{found:?}");
    assert!(tree.contains("Not here yet"), "{tree}");
}

struct Page(gpui_kit::AnyView);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

#[gpui_kit::test]
fn command_without_a_word_is_not_for_widgets(cx: &mut TestAppContext) {
    let mut registry = Registry::default();
    registry.command(command("forget-everything", "settings", None));
    registry.command(command("open-library", "library", Some("library")));
    cx.update(|cx| {
        registry.install(cx);
        let ui = ui(cx);
        let may = |area: &str| [Permission::Do { area: area.to_owned() }];
        let run = |id: &str, grants: Option<&[Permission]>, cx: &mut App| Registry::run(id, grants, &ui, cx);

        assert_eq!(
            run("forget-everything", Some(&may("settings")), cx),
            Err(Refused::NotAllowed)
        );
        assert_eq!(run("forget-everything", Some(&[]), cx), Err(Refused::NotAllowed));
        assert_eq!(run("open-library", Some(&may("queue")), cx), Err(Refused::NotAllowed));
        assert_eq!(run("open-library", Some(&[]), cx), Err(Refused::NotAllowed));
        assert_eq!(run("no-such-command", None, cx), Err(Refused::Unknown));
        assert_eq!(ui.nav.current(cx), home(), "nothing of that has run");

        assert_eq!(run("open-library", Some(&may("library")), cx), Ok(()));
        assert_eq!(ui.nav.current(cx), library());
        assert_eq!(run("forget-everything", None, cx), Ok(()), "the user may do everything");
    });
}

#[gpui_kit::test]
fn the_way_back_is_fifty_pages_long(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let nav = Nav::new(home(), cx);
        let page = |id: i64| Route {
            kind: RouteKind::Album,
            id: Some(id),
            text: None,
        };
        nav.back(cx);
        assert_eq!(nav.current(cx), home(), "there is nothing before the first page");

        nav.go(page(1), cx);
        let scroll: ScrollHandle = nav.keep("songs", cx);
        scroll.set_offset(point(px(0.0), px(-340.0)));
        nav.go(page(2), cx);
        assert_eq!(
            nav.keep::<ScrollHandle>("songs", cx).offset().y,
            px(0.0),
            "another page, another list"
        );
        nav.back(cx);
        assert_eq!(nav.current(cx), page(1));
        assert_eq!(
            nav.keep::<ScrollHandle>("songs", cx).offset().y,
            px(-340.0),
            "the list is where it was"
        );

        nav.go(page(1), cx);
        nav.back(cx);
        assert_eq!(nav.current(cx), home(), "opening the same page again is no step");

        for id in 0..80 {
            nav.go(page(id), cx);
        }
        let mut steps = 1;
        while nav.can_go_back(cx) {
            nav.back(cx);
            steps += 1;
        }
        assert_eq!(steps, LONGEST);
        assert_eq!(nav.current(cx), page(30));
    });
}

#[test]
fn chosen_time_stays() {
    let engine = FakeEngine::new();
    let slice = |play, position_ms, at_mono_ms, seek_sequence| PlaybackSlice {
        status: PlayStatus::Playing,
        play,
        position_ms,
        at_mono_ms,
        seek_sequence,
        duration_ms: 240_000,
        ..PlaybackSlice::default()
    };
    let mut head = Playhead::default();
    let old = slice(7, 10_000, 1_000, 0);
    engine.set_playback(old.clone());
    assert_eq!(head.at(&old, 3_000), 12_000, "it runs between two slices");

    head.hold(50_000);
    assert_eq!(head.at(&old, 3_100), 50_000, "under the finger");
    head.let_go(50_000, &*engine);
    for later in [3_200, 4_000, 9_000] {
        assert_eq!(head.at(&old, later), 50_000, "the old slice does not pull it back");
    }

    // A second one, before the engine has answered the first.
    head.hold(80_000);
    head.let_go(80_000, &*engine);
    assert_eq!(head.at(&old, 9_100), 80_000);
    assert_eq!(
        head.at(&slice(7, 50_000, 9_100, 1), 9_200),
        80_000,
        "the answer to the first one is old news"
    );
    let done = slice(7, 80_000, 9_300, 2);
    assert_eq!(head.at(&done, 9_400), 80_100, "now it runs again");
    assert_eq!(
        head.at(&slice(7, 20_000, 9_500, 2), 9_500),
        20_000,
        "and follows whoever else seeks"
    );

    // The song ends right after a seek.
    engine.set_playback(done);
    head.let_go(239_000, &*engine);
    assert_eq!(
        head.at(&slice(8, 0, 10_000, 2), 10_050),
        50,
        "a seek in the last song says nothing about this one"
    );

    let seek = |ms, play, sequence| Intent::Playback(PlaybackIntent::SeekTo { ms, play, sequence });
    assert_eq!(
        engine.intents(),
        [seek(50_000, 7, 1), seek(80_000, 7, 2), seek(239_000, 7, 3)]
    );
}

struct Following {
    seen: Vec<u32>,
    drawn: usize,
}

impl Render for Following {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.drawn += 1;
        div()
    }
}

#[gpui_kit::test]
fn a_view_follows_a_slice(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let at = |position_ms| PlaybackSlice {
        position_ms,
        ..PlaybackSlice::default()
    };
    let source = engine.clone();
    let (view, cx) = open(cx, move |_, cx| {
        cx.new(|cx| {
            follow(&source.slices().playback, cx, |view: &mut Following, slice, _| {
                view.seen.push(slice.position_ms)
            });
            Following {
                seen: Vec::new(),
                drawn: 0,
            }
        })
    });
    let drawn = view.read_with(cx, |view, _| view.drawn);
    engine.set_playback(at(10));
    cx.run_until_parked();
    engine.set_playback(at(20));
    engine.set_playback(at(30));
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(view.seen, [10, 30], "only the newest one counts");
        assert!(view.drawn >= drawn + 2, "each time it is drawn again");
    });
}

#[gpui_kit::test]
fn filtered_views_skip_position_ticks(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let source = engine.clone();
    let (view, cx) = open(cx, move |_, cx| {
        cx.new(|cx| {
            au_ui_kit::follow_when(
                &source.slices().playback,
                cx,
                |old, new| old.play != new.play,
                |view: &mut Following, slice, _| view.seen.push(slice.position_ms),
            );
            Following {
                seen: Vec::new(),
                drawn: 0,
            }
        })
    });
    let mut slice = PlaybackSlice {
        position_ms: 10,
        ..Default::default()
    };
    engine.set_playback(slice.clone());
    cx.run_until_parked();
    slice.play += 1;
    slice.position_ms = 20;
    engine.set_playback(slice);
    cx.run_until_parked();
    view.read_with(cx, |view, _| assert_eq!(view.seen, [20]));
}

struct Moving {
    preset: Preset,
    target: f32,
    at: f32,
}

impl Render for Moving {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.at = spring("at", self.target, self.preset, window, cx);
        div()
    }
}

#[gpui_kit::test]
fn animation_categories_default_on_and_respect_both_overrides(cx: &mut TestAppContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        cx.set_reduce_motion(false);
        let mut settings = au_contracts::engine::SettingsSlice {
            values: Arc::default(),
            logins: Vec::new(),
        };
        for category in Category::ALL {
            assert!(category.enabled(cx));
            let key = category.key();
            assert_eq!(Category::from_key(&key), Some(category));
            Arc::make_mut(&mut settings.values).insert(key.clone(), false.into());
            Preferences::from(&settings).apply(cx);
            for other in Category::ALL {
                assert_eq!(other.enabled(cx), other != category);
            }
            Arc::make_mut(&mut settings.values).insert(key, "invalid".into());
            Preferences::from(&settings).apply(cx);
            assert!(category.enabled(cx));
        }
        set_theme(&theme(ThemeMode::Dark), cx);
        assert!(Category::ALL.into_iter().all(|category| !category.enabled(cx)));
        set_theme(&moving(ThemeMode::Dark), cx);
        assert!(Category::ALL.into_iter().all(|category| category.enabled(cx)));
        cx.set_reduce_motion(true);
        assert!(Category::ALL.into_iter().all(|category| !category.enabled(cx)));
    });
}

#[gpui_kit::test]
fn menu_and_dropdown_entrances_stop_without_replaying_on_reset(cx: &mut TestAppContext) {
    use au_ui_kit::controls::{Entry, PopupMenuItem, menu_choice};
    use gpui_kit::component::searchable_list::SearchableListItem as _;

    struct Choice(Category);
    impl Render for Choice {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            if self.0 == Category::Menus {
                let PopupMenuItem::ElementItem { render, .. } = menu_choice("Action") else {
                    panic!("custom menu content");
                };
                render(window, cx)
            } else {
                Entry::new("option", "Option").render(window, cx).into_any_element()
            }
        }
    }

    for category in [Category::Menus, Category::Dropdowns] {
        let (_, cx) = open(cx, |_, cx| cx.new(|_| Choice(category)));
        let requests = |cx: &mut VisualTestContext| cx.update(|window, cx| window.simulate_next_frame(cx));
        assert!(requests(cx) > 0, "{category:?} starts moving on mount");
        cx.update(|_, cx| {
            let settings = au_contracts::engine::SettingsSlice {
                values: Arc::new([(category.key(), false.into())].into()),
                logins: Vec::new(),
            };
            Preferences::from(&settings).apply(cx);
        });
        frame(cx);
        requests(cx);
        frame(cx);
        assert_eq!(requests(cx), 0, "{category:?} stops when disabled");
        cx.update(|_, cx| Preferences::default().apply(cx));
        frame(cx);
        assert_eq!(requests(cx), 0, "{category:?} stays at rest");
    }
}

#[gpui_kit::test]
fn spring_settles(cx: &mut TestAppContext) {
    const FRAME: Duration = Duration::from_millis(4);
    for preset in Preset::ALL {
        let (view, cx) = open(cx, |_, cx| {
            cx.new(|_| Moving {
                preset,
                target: 0.0,
                at: 0.0,
            })
        });
        view.update(cx, |view, cx| {
            view.target = 1.0;
            cx.notify();
        });
        let mut since = Duration::ZERO;
        let mut highest: f32 = 0.0;
        while since < preset.settles_in() * 3 {
            frame(cx);
            let at = view.read_with(cx, |view, _| view.at);
            highest = highest.max(at);
            if since >= preset.settles_in() {
                assert!((at - 1.0).abs() <= 0.005, "{preset:?} is at {at} after {since:?}");
            }
            cx.executor().advance_clock(FRAME);
            since += FRAME;
        }
        assert!(highest <= 1.08, "{preset:?} went up to {highest}");
        assert_eq!(view.read_with(cx, |view, _| view.at), 1.0, "{preset:?} comes to rest");
    }
}

#[gpui_kit::test]
fn less_motion_is_no_spring(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, |_, cx| {
        cx.new(|_| Moving {
            preset: Preset::Soft,
            target: 0.0,
            at: 0.0,
        })
    });
    cx.update(|_, cx| set_theme(&theme(ThemeMode::Dark), cx));
    view.update(cx, |view, cx| {
        view.target = 1.0;
        cx.notify();
    });
    frame(cx);
    assert_eq!(view.read_with(cx, |view, _| view.at), 1.0);
}

#[test]
fn gallery_in_light_dark_and_black() {
    for (name, mode) in [
        ("light", ThemeMode::Light),
        ("dark", ThemeMode::Dark),
        ("black", ThemeMode::Amoled),
    ] {
        shot(&format!("gallery-{name}"), DESKTOP, mode, |window, cx| {
            Gallery::new(window, cx).into()
        });
    }
}

#[test]
fn the_same_view_gives_the_same_bytes() {
    let picture = || draw(DESKTOP, ThemeMode::Dark, |window, cx| Gallery::new(window, cx).into()).expect("it is drawn");
    assert!(picture() == picture());
}

#[test]
fn a_changed_picture_is_shown() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("au-ui-kit-shots");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("there is a folder for tests");
    let kept = folder.join("page.png");
    let there = |end: &str| folder.join(format!("page.{end}.png")).exists();
    let mut picture = image::RgbaImage::from_pixel(100, 100, image::Rgba([20, 40, 60, 255]));

    let missing = testing::compare(&kept, &picture)
        .expect_err("nobody has looked at it yet")
        .to_string();
    assert!(missing.contains("page.new.png") && there("new"), "{missing}");

    picture.save(&kept).expect("it can be saved");
    testing::compare(&kept, &picture).expect("it is the same");
    for x in 0..50 {
        picture.put_pixel(x, 0, image::Rgba([255, 255, 255, 255]));
    }
    testing::compare(&kept, &picture).expect("half a percent is allowed");
    assert!(!there("diff"));
    picture.put_pixel(50, 0, image::Rgba([255, 255, 255, 255]));
    let changed = testing::compare(&kept, &picture).expect_err("more is not").to_string();
    assert!(changed.contains("0.51 %") && there("diff"), "{changed}");
    let other = testing::compare(&kept, &image::RgbaImage::new(90, 100))
        .expect_err("another size")
        .to_string();
    assert!(other.contains("(90, 100)"), "{other}");
    fs::remove_dir_all(&folder).expect("it was ours");
}

#[test]
fn a_window_can_be_small() {
    let small = draw(size(px(400.0), px(300.0)), ThemeMode::Dark, |window, cx| {
        Gallery::new(window, cx).into()
    });
    assert_eq!(small.expect("it is drawn").dimensions(), (400, 300));
}

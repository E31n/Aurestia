#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::audio::{OutputDevice, OutputKind};
use au_contracts::engine::{
    Intent, PlayStatus, PlaybackSlice, SettingKey, SettingsIntent, SettingsSlice, SleepMode, SleepState, ThemeIntent,
};
use au_contracts::ids::{ArtistId, TrackId};
use au_contracts::model::{ArtistRef, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme};
use au_ui_shell::window::Shell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyView, App, AppContext, Bounds, Context, FontWeight, InteractiveElement as _, IntoElement, Modifiers,
    ParentElement, Pixels, Point, Render, Size, Styled, TestAppContext, TestSupportExt as _, VisualTestContext, Window,
    div, px, text,
};
use serde_json::{Value, json};

fn route(kind: RouteKind) -> Route {
    Route {
        kind,
        id: None,
        text: None,
    }
}

struct TestPage {
    name: &'static str,
}

impl Render for TestPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().id("bar-test-page").test_support().size_full().p_6().child(
            div()
                .text_size(px(20.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text!(self.name)),
        )
    }
}

fn page(_: Route, _: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|_| TestPage { name: "Tracks page" }).into()
}

fn register_pages(reg: &mut Registry) {
    for kind in [
        RouteKind::Home,
        RouteKind::Player,
        RouteKind::Queue,
        RouteKind::Lyrics,
        RouteKind::Visualizer,
        RouteKind::Tracks,
        RouteKind::Albums,
        RouteKind::Playlists,
        RouteKind::Search,
    ] {
        reg.view(kind, page);
    }
}

fn test_track() -> Track {
    Track {
        id: TrackId(11),
        title: "Test Tone".into(),
        artists: vec![ArtistRef {
            id: ArtistId(3),
            name: "Demo Artist".into(),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 240_000,
        cover: None,
        versions: Vec::new(),
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn paused_slice() -> PlaybackSlice {
    PlaybackSlice {
        status: PlayStatus::Paused,
        play: 4,
        track: Some(test_track()),
        position_ms: 62_000,
        at_mono_ms: 0,
        duration_ms: 240_000,
        ..PlaybackSlice::default()
    }
}

fn settings_with_bar(value: Value) -> SettingsSlice {
    let mut values = BTreeMap::new();
    values.insert(SettingKey::Ui("player-bar".into()), value);
    SettingsSlice {
        values: Arc::new(values),
        ..SettingsSlice::default()
    }
}

struct Session {
    engine: Arc<FakeEngine>,
    ui: UiCx,
}

fn open(cx: &mut TestAppContext, setup: impl FnOnce(&FakeEngine)) -> (Session, &mut VisualTestContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let engine = FakeEngine::new();
    setup(&engine);
    let ui = cx.update(|cx| {
        let ui = UiCx {
            engine: engine.clone(),
            nav: Nav::new(route(RouteKind::Tracks), cx),
        };
        ui.share(cx);
        ui
    });
    let open_ui = ui.clone();
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|_| Shell::new(open_ui, reg));
        Root::new(shell, window, cx)
    });
    vcx.simulate_resize(DESKTOP);
    frame(vcx);
    (Session { engine, ui }, vcx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn tree_nodes(cx: &mut VisualTestContext) -> Vec<Value> {
    cx.simulate_accessibility_activation();
    frame(cx);
    let raw = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility gives a tree");
    let tree: Value = serde_json::from_str(&raw).expect("the tree is JSON");
    tree["nodes"]
        .as_object()
        .expect("it has nodes")
        .values()
        .cloned()
        .collect()
}

fn labelled(found: &[Value], expected: &str) -> bool {
    found
        .iter()
        .any(|node| node["aria"]["role"].as_str() == Some("Label") && node["aria"]["value"].as_str() == Some(expected))
}

fn bounds_of(cx: &mut VisualTestContext, id: &'static str) -> Bounds<Pixels> {
    cx.update(|window, _| window.find(id).bounds())
}

fn center_of(cx: &mut VisualTestContext, id: &'static str) -> Point<Pixels> {
    bounds_of(cx, id).center()
}

fn present(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn action_intents(engine: &FakeEngine) -> Vec<Intent> {
    engine
        .intents()
        .into_iter()
        .filter(|intent| !matches!(intent, Intent::Theme(ThemeIntent::SystemLooks { .. })))
        .collect()
}

#[gpui_kit::test]
fn choosing_a_style_is_kept(cx: &mut TestAppContext) {
    let (session, cx) = open(cx, |engine| {
        engine.set_playback(paused_slice());
    });

    let more_at = center_of(cx, "shell-more-slot");
    cx.simulate_click(more_at, Modifiers::none());
    frame(cx);

    // At 1280 px with default extras there is no overflow: 0 = "Style" label, 1 = "Classic", 2 = "Line".
    let line_at = cx.update(|window, _| window.find(2_usize).bounds().center());
    cx.simulate_click(line_at, Modifiers::none());
    frame(cx);

    let intents = action_intents(&session.engine);
    let saved = intents.iter().find_map(|intent| match intent {
        Intent::Settings(SettingsIntent::Set { key, value }) if *key == SettingKey::Ui("player-bar".into()) => {
            Some(value)
        }
        _ => None,
    });
    let value = saved.expect("expected SettingsIntent::Set for ui.player-bar");
    assert_eq!(value["style"], "line");
    assert!(value["buttons"].as_array().unwrap().contains(&json!("visualizer")));
}

#[gpui_kit::test]
fn floating_sits_inside_the_frame_and_reserves_the_bottom_of_the_page(cx: &mut TestAppContext) {
    let (session, cx) = open(cx, |engine| engine.set_playback(paused_slice()));
    assert_eq!(bounds_of(cx, "shell-player-bar").left(), px(0.));
    let more = center_of(cx, "shell-more-slot");
    cx.simulate_click(more, Modifiers::none());
    frame(cx);
    // Style heading, Classic, Line, Compact, Floating.
    cx.update(|window, cx| window.click(4_usize, cx));
    frame(cx);
    assert!(action_intents(&session.engine).iter().any(|intent| matches!(
        intent,
        Intent::Settings(SettingsIntent::Set { key, value })
            if *key == SettingKey::Ui("player-bar".into()) && value["style"] == "floating" && value.get("tint").is_none()
    )));
    for width in [1280., 900., 720., 320.] {
        cx.simulate_resize(Size {
            width: px(width),
            height: px(800.),
        });
        frame(cx);
        let page = bounds_of(cx, "bar-test-page");
        let bar = bounds_of(cx, "shell-player-bar");
        assert!(bar.left() > page.left() && bar.right() < page.right());
        assert!(bar.top() > page.bottom());
        let bottom = if width < 720. {
            bounds_of(cx, "shell-bottom-nav").top()
        } else {
            assert!(bounds_of(cx, "shell-more-slot").right() <= bar.right());
            assert!((center_of(cx, "shell-play-slot").x - bar.center().x).abs() <= px(1.));
            px(800. - 8.)
        };
        assert!(bar.bottom() < bottom);
        assert!(bounds_of(cx, "shell-next-slot").right() < bar.right());
        assert!(bounds_of(cx, "shell-visualizer-slot").right() <= bar.right());
        assert!(present(cx, "shell-seek-slot"));
    }
    cx.simulate_resize(DESKTOP);
    session
        .engine
        .set_settings(settings_with_bar(json!({ "style": "classic" })));
    frame(cx);
    assert_eq!(bounds_of(cx, "shell-player-bar").left(), px(0.));
}

#[gpui_kit::test]
fn visualizer_opens_its_page_and_returns_on_desktop_and_phone(cx: &mut TestAppContext) {
    let (session, cx) = open(cx, |engine| engine.set_playback(paused_slice()));
    for width in [1280., 900., 320.] {
        cx.simulate_resize(Size {
            width: px(width),
            height: px(800.),
        });
        frame(cx);
        let visualizer = bounds_of(cx, "shell-visualizer-slot");
        assert!(visualizer.right() <= px(width));
        assert!(visualizer.left() >= bounds_of(cx, "shell-next-slot").right());
        for kind in [RouteKind::Visualizer, RouteKind::Tracks] {
            cx.simulate_click(visualizer.center(), Modifiers::none());
            frame(cx);
            assert_eq!(cx.update(|_, cx| session.ui.nav.current(cx)), route(kind));
            let nodes = tree_nodes(cx);
            let button = nodes
                .iter()
                .find(|node| node["aria"]["role"] == "Button" && node["aria"]["label"] == "Visualiser")
                .expect("visualizer button");
            assert_eq!(
                button["aria"]["toggled"],
                if kind == RouteKind::Visualizer { "True" } else { "False" }
            );
        }
    }
}

#[gpui_kit::test]
fn visualizer_is_in_more_when_the_side_is_full(cx: &mut TestAppContext) {
    let (session, cx) = open(cx, |engine| {
        engine.set_playback(paused_slice());
        engine.set_settings(settings_with_bar(
            json!({ "buttons": ["volume", "queue", "visualizer"] }),
        ));
    });
    cx.simulate_resize(Size {
        width: px(760.),
        height: px(800.),
    });
    frame(cx);
    assert!(present(cx, "shell-volume-slot"));
    assert!(present(cx, "shell-queue-slot"));
    assert!(!present(cx, "shell-visualizer-slot"));
    let more = center_of(cx, "shell-more-slot");
    cx.simulate_click(more, Modifiers::none());
    frame(cx);
    assert!(tree_nodes(cx).iter().any(|node| node["aria"]["label"] == "Visualiser"));
    // The only overflow action precedes the style and visibility choices.
    cx.update(|window, cx| window.click(0_usize, cx));
    frame(cx);
    assert_eq!(
        cx.update(|_, cx| session.ui.nav.current(cx)),
        route(RouteKind::Visualizer)
    );
}

#[gpui_kit::test]
fn hidden_buttons_are_gone(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, |engine| {
        engine.set_playback(paused_slice());
        engine.set_settings(settings_with_bar(json!({
            "buttons_version": 2,
            "buttons": ["like", "queue"]
        })));
    });

    assert!(present(cx, "shell-like-slot"));
    assert!(present(cx, "shell-queue-slot"));
    assert!(!present(cx, "shell-shuffle-slot"));
    assert!(!present(cx, "shell-repeat-slot"));
    assert!(!present(cx, "shell-volume-slot"));
    assert!(!present(cx, "shell-output-slot"));
    assert!(!present(cx, "shell-lyrics-slot"));
    assert!(!present(cx, "shell-visualizer-slot"));
    assert!(!present(cx, "shell-speed-slot"));
    assert!(!present(cx, "shell-sleep-slot"));
    assert!(!present(cx, "shell-mini-slot"));
}

#[gpui_kit::test]
fn the_sleep_menu_says_what_is_left(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, |engine| {
        engine.set_mono_ms(60_000);
        engine.set_playback(PlaybackSlice {
            sleep: Some(SleepState {
                mode: SleepMode::After { minutes: 30 },
                ends_at_mono_ms: Some(60_000 + 11 * 60_000 + 5_000),
            }),
            ..paused_slice()
        });
        engine.set_settings(settings_with_bar(json!({ "buttons": ["sleep"] })));
    });
    let at = center_of(cx, "shell-sleep-slot");
    cx.simulate_click(at, Modifiers::default());
    frame(cx);
    let nodes = tree_nodes(cx);
    let found = nodes
        .iter()
        .filter_map(|n| n["aria"]["label"].as_str())
        .collect::<Vec<_>>();
    assert!(found.contains(&"12 min left"), "{found:?}");
}

#[gpui_kit::test]
fn sleep_timer_shows_time_left(cx: &mut TestAppContext) {
    let mut play = paused_slice();
    let mut track = test_track();
    track.trim.end_ms = Some(182_000);
    play.track = Some(track);
    play.dsp.speed = 2.0;
    play.sleep = Some(SleepState {
        mode: SleepMode::EndOfTrack,
        ends_at_mono_ms: None,
    });
    let (session, cx) = open(cx, |engine| {
        engine.set_playback(play.clone());
        engine.set_settings(settings_with_bar(json!({ "buttons": ["sleep"] })));
    });
    let at = center_of(cx, "shell-sleep-slot");
    cx.simulate_click(at, Modifiers::default());
    frame(cx);
    session.engine.set_mono_ms(10_000);
    assert!(tree_nodes(cx).iter().any(|node| node["aria"]["label"] == "1:00 left"));

    play.status = PlayStatus::Playing;
    play.at_mono_ms = 10_000;
    session.engine.set_playback(play);
    session.engine.set_mono_ms(11_000);
    assert!(tree_nodes(cx).iter().any(|node| node["aria"]["label"] == "0:59 left"));
    session.engine.set_mono_ms(12_000);
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    assert!(tree_nodes(cx).iter().any(|node| node["aria"]["label"] == "0:58 left"));
}

#[gpui_kit::test]
fn loading_shows_no_full_line(cx: &mut TestAppContext) {
    let mut track = test_track();
    track.duration_ms = 0;
    let (session, cx) = open(cx, move |engine| {
        engine.set_playback(PlaybackSlice {
            status: PlayStatus::Loading,
            play: 1,
            track: Some(track),
            position_ms: 0,
            at_mono_ms: 0,
            duration_ms: 0,
            ..PlaybackSlice::default()
        });
    });

    let shown = tree_nodes(cx);
    assert!(labelled(&shown, "–:––"), "loading with length 0 shows –:––");
    assert!(present(cx, "shell-seek-slot"));
    // The band stands in the place of the slider, which has the thumb.
    assert!(present(cx, "shell-seek-loading"));

    // There is nothing to play or to pause yet.
    let waits = shown
        .iter()
        .any(|node| node["aria"]["label"].as_str() == Some("The song is loading"));
    assert!(waits, "{shown:?}");
    let play = center_of(cx, "shell-play");
    cx.simulate_click(play, Modifiers::none());
    frame(cx);
    let pressed = action_intents(&session.engine)
        .into_iter()
        .any(|intent| matches!(intent, Intent::Playback(_)));
    assert!(!pressed, "the button waits as well");
}

#[gpui_kit::test]
fn the_right_time_switches_to_what_is_left(cx: &mut TestAppContext) {
    let (session, cx) = open(cx, |engine| {
        engine.set_playback(paused_slice());
    });

    let shown = tree_nodes(cx);
    assert!(labelled(&shown, "1:02"));
    assert!(labelled(&shown, "4:00"));

    let right_at = center_of(cx, "shell-time-right");
    cx.simulate_click(right_at, Modifiers::none());
    frame(cx);

    let shown = tree_nodes(cx);
    assert!(labelled(&shown, "-2:58"), "right time switches to remaining");

    let saved = action_intents(&session.engine)
        .into_iter()
        .find_map(|intent| match intent {
            Intent::Settings(SettingsIntent::Set { key, value }) if key == SettingKey::Ui("player-bar".into()) => {
                Some(value)
            }
            _ => None,
        });
    let value = saved.expect("expected SettingsIntent::Set for ui.player-bar");
    assert_eq!(value["remaining"], true);
}

#[gpui_kit::test]
fn the_centre_is_centred(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, |engine| {
        engine.set_playback(paused_slice());
    });
    cx.simulate_resize(Size {
        width: px(1280.0),
        height: px(800.0),
    });
    frame(cx);

    let play_center_x = f32::from(center_of(cx, "shell-play-slot").x);
    assert!(
        (play_center_x - 640.0).abs() <= 2.0,
        "expected play button centred at 640 px, got {play_center_x}"
    );
}

#[gpui_kit::test]
fn output_menu_lists_the_current_devices(cx: &mut TestAppContext) {
    let (session, cx) = open(cx, |engine| engine.set_playback(paused_slice()));
    let mut slice = paused_slice();
    slice.outputs.push(OutputDevice {
        key: "phones".into(),
        name: "Studio headphones".into(),
        kind: OutputKind::Headphones,
        is_default: false,
        sample_rate_hz: None,
    });
    session.engine.set_playback(slice);
    let at = center_of(cx, "shell-output-slot");
    cx.simulate_click(at, Modifiers::none());
    frame(cx);
    assert!(
        tree_nodes(cx)
            .iter()
            .any(|node| node["aria"]["label"] == "Studio headphones")
    );
}

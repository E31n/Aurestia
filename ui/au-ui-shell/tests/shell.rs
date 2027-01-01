#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use au_contracts::audio::Span;
use au_contracts::engine::{
    Intent, LibraryIntent, Notice, NoticeLevel, PlayStatus, PlayTarget, PlaybackIntent, PlaybackSlice, Query,
    QueryResult, RecentItem, RecentKind, SettingKey, SettingsIntent, SettingsSlice, ThemeIntent, UiRequest,
};
use au_contracts::ids::{AlbumId, ArtistId, PlaylistId, TrackId};
use au_contracts::model::{AlbumRef, ArtistRef, Playlist, PlaylistKind, SyncState, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::platform::Private;
use au_contracts::theme::ThemeMode;
use au_contracts::widget::Permission;
use au_testkit::FakeEngine;
use au_ui_kit::controls::{field, field_state};
use au_ui_kit::testing::{DESKTOP, shot, theme};
use au_ui_kit::{Command, Nav, Registry, Tokens, UiCx, home, set_theme, t, top_field};
use au_ui_shell::window::{Shell, window_options};
use gpui_kit::component::Root;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyView, AnyWindowHandle, App, AppContext, Background, Bounds, Context, ElementId, Entity, FontWeight, IntoElement,
    Modifiers, MouseButton, NavigationDirection, ParentElement, Pixels, PlatformDisplay, Point, Render, Size, Styled,
    TestAppContext, VisualTestContext, Window, WindowBounds, div, point, px, text,
};
use serde_json::{Value, json};

fn route(kind: RouteKind) -> Route {
    Route {
        kind,
        id: None,
        text: None,
    }
}

fn page_name(kind: RouteKind) -> &'static str {
    match kind {
        RouteKind::Home => "Home page",
        RouteKind::Player => "Player page",
        RouteKind::Queue => "Queue page",
        RouteKind::Lyrics => "Lyrics page",
        RouteKind::Tracks => "Tracks page",
        RouteKind::Albums => "Albums page",
        RouteKind::Artists => "Artists page",
        RouteKind::Playlists => "Playlists page",
        RouteKind::Search => "Search page",
        _ => "Some page",
    }
}

struct TestPage {
    name: &'static str,
}

impl Render for TestPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        div()
            .size_full()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .p_6()
            .child(
                div()
                    .text_size(px(20.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(self.name)),
            )
    }
}

fn page(route: Route, _: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|_| TestPage {
        name: page_name(route.kind),
    })
    .into()
}

struct TypingPage {
    input: Entity<InputState>,
}

impl Render for TypingPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p_6().child(field(&self.input, "Find"))
    }
}

fn typing_page(_: Route, _: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| TypingPage {
        input: field_state("Find", window, cx),
    })
    .into()
}

fn register_pages(reg: &mut Registry) {
    for kind in [
        RouteKind::Home,
        RouteKind::Player,
        RouteKind::Queue,
        RouteKind::Lyrics,
        RouteKind::Tracks,
        RouteKind::Albums,
        RouteKind::Album,
        RouteKind::Artists,
        RouteKind::Artist,
        RouteKind::Playlists,
        RouteKind::Search,
    ] {
        reg.view(kind, page);
    }
}

fn demo_track(liked: bool) -> Track {
    Track {
        id: TrackId(7),
        title: "Morning Rain".into(),
        artists: vec![ArtistRef {
            id: ArtistId(1),
            name: "The Testers".into(),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 240_000,
        cover: None,
        versions: Vec::new(),
        state: TrackState {
            liked,
            ..TrackState::default()
        },
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn paused_slice() -> PlaybackSlice {
    PlaybackSlice {
        status: PlayStatus::Paused,
        play: 4,
        track: Some(demo_track(true)),
        position_ms: 62_000,
        at_mono_ms: 0,
        duration_ms: 240_000,
        buffered: vec![
            Span {
                start_ms: 0,
                end_ms: 60_000,
            },
            Span {
                start_ms: 120_000,
                end_ms: 180_000,
            },
        ],
        ..PlaybackSlice::default()
    }
}

fn notice(key: &str, level: NoticeLevel) -> Notice {
    Notice {
        level,
        key: key.to_owned(),
        args: BTreeMap::new(),
        action: None,
    }
}

struct Session {
    engine: Arc<FakeEngine>,
    ui: UiCx,
    window: AnyWindowHandle,
}

fn open(
    cx: &mut TestAppContext,
    reg: Registry,
    start: Route,
    setup: impl FnOnce(&FakeEngine),
) -> (Session, &mut VisualTestContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let engine = FakeEngine::new();
    setup(&engine);
    let ui = cx.update(|cx| {
        let ui = UiCx {
            engine: engine.clone(),
            nav: Nav::new(start, cx),
        };
        ui.share(cx);
        ui
    });
    let open_ui = ui.clone();
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|_| Shell::new(open_ui, reg));
        Root::new(shell, window, cx)
    });
    let window = vcx.update(|window, _| window.window_handle());
    vcx.simulate_resize(DESKTOP);
    frame(vcx);
    (Session { engine, ui, window }, vcx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn tree(cx: &mut VisualTestContext) -> Value {
    cx.simulate_accessibility_activation();
    frame(cx);
    let json = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility gives a tree");
    serde_json::from_str(&json).expect("the tree is JSON")
}

fn nodes(tree: &Value) -> Vec<Value> {
    tree["nodes"]
        .as_object()
        .expect("it has nodes")
        .values()
        .cloned()
        .collect()
}

fn tree_nodes(cx: &mut VisualTestContext) -> Vec<Value> {
    nodes(&tree(cx))
}

fn labelled(found: &[Value], expected: &str) -> bool {
    found
        .iter()
        .any(|node| node["aria"]["role"].as_str() == Some("Label") && node["aria"]["value"].as_str() == Some(expected))
}

fn button(found: &[Value], name: &str) -> Option<Value> {
    found
        .iter()
        .find(|node| node["aria"]["role"].as_str() == Some("Button") && node["aria"]["label"].as_str() == Some(name))
        .cloned()
}

fn slider(found: &[Value], name: &str) -> Option<Value> {
    found
        .iter()
        .find(|node| node["aria"]["role"].as_str() == Some("Slider") && node["aria"]["label"].as_str() == Some(name))
        .cloned()
}

fn bounds_of(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Bounds<Pixels> {
    cx.update(|window, _| window.find(id).bounds())
}

fn center_of(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Point<Pixels> {
    cx.update(|window, _| window.find(id).bounds().center())
}

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn current(session: &Session, cx: &mut VisualTestContext) -> Route {
    cx.update(|_, cx| session.ui.nav.current(cx))
}

fn go(session: &Session, cx: &mut VisualTestContext, kind: RouteKind) {
    cx.update(|_, cx| session.ui.nav.go(route(kind), cx));
    frame(cx);
}

fn width_of(bounds: Bounds<Pixels>) -> f32 {
    f32::from(bounds.size.width)
}

fn action_intents(engine: &FakeEngine) -> Vec<Intent> {
    engine
        .intents()
        .into_iter()
        .filter(|intent| !matches!(intent, Intent::Theme(ThemeIntent::SystemLooks { .. })))
        .collect()
}

fn height_of(bounds: Bounds<Pixels>) -> f32 {
    f32::from(bounds.size.height)
}

fn top_of(bounds: Bounds<Pixels>) -> f32 {
    f32::from(bounds.origin.y)
}

#[gpui_kit::test]
fn gradient_defaults_to_off_at_startup_and_after_reset(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |_| {});
    assert!(!cx.update(|_, cx| Tokens::get(cx).gradient_enabled()));
    session.engine.set_settings(SettingsSlice {
        values: Arc::new(BTreeMap::from([(
            SettingKey::Ui(au_ui_kit::GRADIENT_SETTING.into()),
            json!(true),
        )])),
        ..SettingsSlice::default()
    });
    frame(cx);
    assert!(cx.update(|_, cx| Tokens::get(cx).gradient_enabled()));
    session.engine.set_settings(SettingsSlice::default());
    frame(cx);
    assert!(!cx.update(|_, cx| Tokens::get(cx).gradient_enabled()));
}

#[gpui_kit::test]
fn opens_registered_view_and_falls_back(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Home), |_| {});
    assert!(labelled(&tree_nodes(cx), "Home page"));
    assert!(!present(cx, "shell-player-bar"), "the lobby hides the player bar");

    go(&session, cx, RouteKind::Tracks);
    assert!(labelled(&tree_nodes(cx), "Tracks page"));
    assert!(present(cx, "shell-player-bar"), "other pages show the bar");

    go(&session, cx, RouteKind::Player);
    assert!(labelled(&tree_nodes(cx), "Player page"));
    assert!(!present(cx, "shell-player-bar"), "the player page hides the bar");

    go(&session, cx, RouteKind::Folders);
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, "Not here yet"), "an unwritten page says so kindly");
    assert!(labelled(&shown, "This part of the app is still being built."));
    assert!(present(cx, "shell-player-bar"));
}

#[gpui_kit::test]
fn hiding_retires_the_player_bar_and_restores_the_route(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, view) = open(cx, reg, route(RouteKind::Tracks), |_| {});
    assert!(present(view, "shell-player-bar"));
    view.simulate_visibility_change(gpui_kit::WindowVisibility::Hidden);
    view.run_until_parked();
    assert!(!present(view, "shell-player-bar"));
    view.simulate_visibility_change(gpui_kit::WindowVisibility::Visible);
    frame(view);
    assert_eq!(current(&session, view).kind, RouteKind::Tracks);
    assert!(present(view, "shell-player-bar"));
}

#[gpui_kit::test]
fn player_bar_reflects_slice(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    reg.view(RouteKind::Settings, page);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |engine| {
        engine.set_playback(paused_slice());
    });

    let shown = tree_nodes(cx);
    assert!(labelled(&shown, "Morning Rain"));
    assert!(labelled(&shown, "The Testers"));
    assert!(labelled(&shown, "1:02"));
    assert!(labelled(&shown, "4:00"));
    let like = button(&shown, "Like").expect("the like toggle");
    assert_eq!(like["aria"]["toggled"].as_str(), Some("True"));
    let seek = slider(&shown, "Seek").expect("the seek slider");
    assert!((seek["aria"]["numeric_value"].as_f64().expect("a number") - 62_000.0).abs() < 1.0);
    let volume = slider(&shown, "Volume").expect("the volume slider");
    assert!((volume["aria"]["numeric_value"].as_f64().expect("a number") - 80.0).abs() < 0.5);
    assert!(button(&shown, "Play").is_some(), "a paused song offers Play");

    let loaded: Background = cx.update(|_, cx| Tokens::get(cx).ink_subtle.opacity(0.45)).into();
    let mut parts: Vec<_> = cx
        .update(|window, _| window.painted_quads())
        .into_iter()
        .filter(|quad| quad.background == loaded)
        .collect();
    parts.sort_by(|a, b| a.bounds.origin.x.as_f32().total_cmp(&b.bounds.origin.x.as_f32()));
    // What is round and half transparent is painted in several pieces.
    parts.dedup_by_key(|quad| quad.bounds);
    assert_eq!(parts.len(), 2, "two parts of the song are loaded");
    let first = parts[0].bounds;
    let second = parts[1].bounds;
    let width = first.size.width.as_f32();
    assert!(width > 0.0);
    assert!((width - second.size.width.as_f32()).abs() < 4.0, "both are a quarter");
    let gap = second.origin.x.as_f32() - first.origin.x.as_f32();
    assert!((gap - 2.0 * width).abs() < 4.0, "0 to 25 % and 50 to 75 %");

    let like_at = center_of(cx, "shell-like-slot");
    cx.simulate_click(like_at, Modifiers::none());
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Tracks));
    let play_at = center_of(cx, "shell-play-slot");
    cx.simulate_click(play_at, Modifiers::none());
    let next_at = center_of(cx, "shell-next-slot");
    cx.simulate_click(next_at, Modifiers::none());
    let previous_at = center_of(cx, "shell-previous-slot");
    cx.simulate_click(previous_at, Modifiers::none());

    let seek_bounds = bounds_of(cx, "shell-seek-slot");
    let seek_at = point(
        px(f32::from(seek_bounds.origin.x) + f32::from(seek_bounds.size.width) * 0.5),
        seek_bounds.center().y,
    );
    cx.simulate_mouse_down(seek_at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(seek_at, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    frame(cx);

    let volume_bounds = bounds_of(cx, "shell-volume-slot");
    let volume_at = point(
        px(f32::from(volume_bounds.origin.x) + f32::from(volume_bounds.size.width) * 0.25),
        volume_bounds.center().y,
    );
    cx.simulate_mouse_down(volume_at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(volume_at, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();

    let intents = action_intents(&session.engine);
    assert_eq!(intents.len(), 6, "{intents:?}");
    let Intent::Library(LibraryIntent::SetLiked { what, on }) = &intents[0] else {
        panic!("expected a like, got {:?}", intents[0]);
    };
    assert!(!*on);
    let PlayTarget::Tracks(ids) = what else {
        panic!("expected a like on tracks");
    };
    assert_eq!(ids.len(), 1);
    assert_eq!(ids[0], TrackId(7));
    assert!(matches!(&intents[1], Intent::Playback(PlaybackIntent::Toggle)));
    assert!(matches!(&intents[2], Intent::Playback(PlaybackIntent::Next)));
    assert!(matches!(&intents[3], Intent::Playback(PlaybackIntent::Previous)));
    match &intents[4] {
        Intent::Playback(PlaybackIntent::SeekTo { ms, play, sequence }) => {
            assert_eq!((*play, *sequence), (4, 1));
            assert!((i64::from(*ms) - 120_000).abs() < 2_000, "{ms}");
        }
        other => panic!("expected a seek, got {other:?}"),
    }
    match &intents[5] {
        Intent::Playback(PlaybackIntent::SetVolume { value }) => {
            assert!((value - 0.25).abs() < 0.05, "{value}");
        }
        other => panic!("expected a volume, got {other:?}"),
    }

    let queue_at = center_of(cx, "shell-queue-slot");
    cx.simulate_click(queue_at, Modifiers::none());
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Queue));
    assert!(labelled(&tree_nodes(cx), "Queue page"));
    let lyrics_at = center_of(cx, "shell-lyrics-slot");
    cx.simulate_click(lyrics_at, Modifiers::none());
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Lyrics));
    assert!(labelled(&tree_nodes(cx), "Lyrics page"));
    for (id, expected) in [
        ("shell-settings", RouteKind::Settings),
        ("shell-settings", RouteKind::Lyrics),
        ("shell-lyrics-slot", RouteKind::Queue),
    ] {
        let at = center_of(cx, id);
        cx.simulate_click(at, Modifiers::none());
        frame(cx);
        assert_eq!(current(&session, cx), route(expected));
    }
    let at = center_of(cx, "shell-queue-slot");
    cx.simulate_click(at, Modifiers::none());
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Tracks));
}

#[gpui_kit::test]
fn time_moves_between_updates(cx: &mut TestAppContext) {
    let playing = PlaybackSlice {
        status: PlayStatus::Playing,
        play: 2,
        track: Some(demo_track(false)),
        position_ms: 10_000,
        at_mono_ms: 1_000,
        duration_ms: 240_000,
        ..PlaybackSlice::default()
    };
    let mut paused = playing.clone();
    paused.status = PlayStatus::Paused;
    paused.position_ms = 13_000;
    paused.at_mono_ms = 4_000;

    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |engine| {
        engine.set_mono_ms(1_000);
        engine.set_playback(playing);
    });
    assert!(labelled(&tree_nodes(cx), "0:10"));
    assert!(labelled(&tree_nodes(cx), "4:00"));

    session.engine.set_mono_ms(2_500);
    cx.executor().advance_clock(Duration::from_millis(1_000));
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, "0:11"), "the time advances by itself between slices");
    let seek = slider(&shown, "Seek").expect("the seek slider");
    assert!((seek["aria"]["numeric_value"].as_f64().expect("a number") - 11_500.0).abs() < 1.0);

    session.engine.set_mono_ms(4_000);
    cx.executor().advance_clock(Duration::from_millis(500));
    frame(cx);
    assert!(
        labelled(&tree_nodes(cx), "0:13"),
        "one slice update, the time keeps moving"
    );

    session.engine.set_playback(paused);
    frame(cx);
    assert!(labelled(&tree_nodes(cx), "0:13"));
    session.engine.set_mono_ms(9_000);
    cx.executor().advance_clock(Duration::from_secs(3));
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, "0:13"), "the time stops while paused");
    assert!(!labelled(&shown, "0:16"));
}

#[gpui_kit::test]
fn narrow_window_switches_layout(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |engine| {
        engine.set_playback(paused_slice());
    });

    let rail = bounds_of(cx, "shell-rail");
    assert!(
        (width_of(rail) - 56.0).abs() < 0.5,
        "it opens with icons only: {rail:?}"
    );
    assert!(!present(cx, "shell-bottom-nav"));
    assert!(present(cx, "shell-player-bar"));
    assert!(present(cx, "shell-output-slot"));
    assert!(present(cx, "shell-volume-slot"));
    let volume = bounds_of(cx, "shell-volume-slot");
    let output = bounds_of(cx, "shell-output-slot");
    assert!(
        output.left() - volume.right() >= px(10.),
        "the volume thumb clears the output button"
    );
    let play = bounds_of(cx, "shell-play-slot");
    assert!(play.left() - bounds_of(cx, "shell-previous-slot").right() >= px(6.));
    assert!(bounds_of(cx, "shell-next-slot").left() - play.right() >= px(6.));

    let resize = |cx: &mut VisualTestContext, width: f32| {
        cx.simulate_resize(Size {
            width: px(width),
            height: px(800.0),
        });
        frame(cx);
    };

    resize(cx, 1_099.0);
    assert!(!present(cx, "shell-output-slot"));

    cx.simulate_resize(Size {
        width: px(900.0),
        height: px(500.0),
    });
    frame(cx);
    let settings = bounds_of(cx, "shell-settings");
    assert!(settings.bottom() <= bounds_of(cx, ("shell-nav", 3_usize)).top());
    assert!(!present(cx, ("shell-nav", 9_usize)));

    resize(cx, 720.0);
    assert!(present(cx, "shell-rail"), "720 px is still the desktop layout");
    assert!(!present(cx, "shell-bottom-nav"));
    assert!((width_of(bounds_of(cx, "shell-rail")) - 56.0).abs() < 0.5);

    resize(cx, 719.0);
    assert!(!present(cx, "shell-rail"), "below 720 px the rail moves to the bottom");
    assert!(present(cx, "shell-bottom-nav"));
    let nav = bounds_of(cx, "shell-bottom-nav");
    assert!((height_of(nav) - 56.0).abs() < 0.5, "{nav:?}");
    assert!(
        (top_of(nav) + height_of(nav) - 800.0).abs() < 1.0,
        "it sits at the bottom"
    );
    let bar = bounds_of(cx, "shell-player-bar");
    assert!((height_of(bar) - 72.0).abs() < 0.5, "{bar:?}");
    assert!(
        top_of(bar) + height_of(bar) <= top_of(nav) + 0.5,
        "the player bar is above it"
    );
    assert!(!present(cx, "shell-volume-slot"), "the phone bar is compact");
    assert!(present(cx, "shell-like-slot"));
    resize(cx, 350.0);
    assert!(present(cx, "shell-settings"));
    let nav = bounds_of(cx, "shell-bottom-nav");
    let first = bounds_of(cx, ("shell-nav-bottom", 0_usize));
    let second_row = bounds_of(cx, ("shell-nav-bottom", 5_usize));
    assert!(first.bottom() <= second_row.top());
    for i in 0..9_usize {
        let button = bounds_of(cx, ("shell-nav-bottom", i));
        assert!(width_of(button) >= 40.0 && height_of(button) >= 40.0);
        assert!(button.origin.x >= px(0.0) && button.origin.x + button.size.width <= px(350.0));
        assert!(top_of(button) >= top_of(nav) && top_of(button) + height_of(button) <= 800.0);
    }
    for (index, kind) in [(2_usize, RouteKind::Albums), (3, RouteKind::Artists)] {
        let id = ("shell-nav-bottom", index);
        cx.update(|window, cx| window.click(id, cx));
        frame(cx);
        assert_eq!(current(&session, cx), route(kind));
        assert_eq!(cx.update(|window, _| window.find(id).selected()), Some(true));
    }
}

#[gpui_kit::test]
fn library_details_keep_their_sidebar_tab_and_link_back_to_the_list(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |_| {});
    for (index, detail, list) in [
        (2_usize, RouteKind::Album, RouteKind::Albums),
        (3, RouteKind::Artist, RouteKind::Artists),
    ] {
        let mut item = route(detail);
        item.id = Some(42);
        cx.update(|_, cx| session.ui.nav.go(item, cx));
        frame(cx);
        for tab in 1..=3_usize {
            let selected = cx.update(|window, _| window.find(("shell-nav", tab)).selected());
            assert_eq!(selected, Some(tab == index), "{detail:?}, tab {tab}");
        }
        cx.update(|window, cx| window.click(("shell-nav", index), cx));
        frame(cx);
        assert_eq!(current(&session, cx), route(list));
        assert!(labelled(&tree_nodes(cx), page_name(list)));
    }
}

#[gpui_kit::test]
fn songs_albums_and_artists_are_consecutive_keyboard_stops(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |_| {});
    let focused = |cx: &mut VisualTestContext, index: usize| {
        cx.update(|window, _| window.find(("shell-nav", index)).focused()) == Some(true)
    };
    for _ in 0..48 {
        cx.update(|window, cx| window.focus_next(cx));
        frame(cx);
        if focused(cx, 1) {
            break;
        }
    }
    assert!(focused(cx, 1), "Songs is reachable with Tab");
    cx.simulate_keystrokes("ctrl-/");
    frame(cx);
    assert!(present(cx, "shortcut-normal"));
    cx.simulate_keystrokes("enter");
    frame(cx);
    assert!(present(cx, "shortcut-capture"));
    cx.simulate_keystrokes("escape");
    frame(cx);
    assert!(!present(cx, "shortcut-capture"));
    assert!(present(cx, "shortcut-normal"));
    cx.simulate_keystrokes("escape");
    frame(cx);
    assert!(focused(cx, 1), "closing both dialogs restores the sidebar");
    for (index, kind) in [(2_usize, RouteKind::Albums), (3, RouteKind::Artists)] {
        cx.simulate_keystrokes("tab");
        frame(cx);
        assert!(focused(cx, index), "Tab reaches {kind:?}");
        cx.update(|window, cx| window.press("enter", cx));
        frame(cx);
        assert_eq!(current(&session, cx), route(kind));
    }
    cx.simulate_keystrokes("shift-tab");
    frame(cx);
    assert!(focused(cx, 2));
    cx.update(|window, cx| window.press("space", cx));
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Albums));
    assert!(action_intents(&session.engine).is_empty());
}

#[gpui_kit::test]
fn floating_strip_overlays_artwork_but_reserves_space_on_lists(cx: &mut TestAppContext) {
    struct Page;
    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            use gpui_kit::{InteractiveElement as _, TestSupportExt as _};
            div()
                .id("page-background")
                .test_support()
                .size_full()
                .relative()
                .child(au_ui_kit::backdrop::veil())
        }
    }
    let mut reg = Registry::default();
    for kind in [RouteKind::Lyrics, RouteKind::Visualizer, RouteKind::Tracks] {
        reg.view(kind, |_, _, _, cx| cx.new(|_| Page).into());
    }
    au_ui_shell::register(&mut reg);
    let (session, view) = open(cx, reg, route(RouteKind::Tracks), |engine| {
        engine.set_playback(paused_slice());
        let mut settings = SettingsSlice::default();
        Arc::make_mut(&mut settings.values).insert(SettingKey::Ui("player-bar".into()), json!({"style":"floating"}));
        engine.set_settings(settings);
    });
    for width in [1280., 420.] {
        view.simulate_resize(Size {
            width: px(width),
            height: px(800.),
        });
        for kind in [RouteKind::Lyrics, RouteKind::Visualizer, RouteKind::Tracks] {
            go(&session, view, kind);
            frame(view);
            let page = bounds_of(view, "page-background");
            let bar = bounds_of(view, "shell-player-bar");
            let inset = view.update(|_, cx| session.ui.nav.player_inset(cx));
            if kind == RouteKind::Tracks {
                assert_eq!(inset, px(0.));
                assert!(page.bottom() < bar.top());
            } else {
                assert!(
                    page.bottom() > bar.bottom(),
                    "{kind:?}: backdrop must extend below the bar"
                );
                assert!(
                    page.bottom() - inset < bar.top(),
                    "{kind:?}: leave a gap above the controls"
                );
            }
        }
    }
}

#[gpui_kit::test]
fn fullscreen_visualizer_keeps_mouse_history_without_the_covered_shell(cx: &mut TestAppContext) {
    struct Full;
    impl Render for Full {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            use gpui_kit::InteractiveElement as _;
            gpui_kit::deferred(div().size_full().occlude())
        }
    }
    let mut reg = Registry::default();
    register_pages(&mut reg);
    reg.view(RouteKind::Visualizer, |_, _, _, cx| cx.new(|_| Full).into());
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |_| {});
    go(&session, cx, RouteKind::Visualizer);
    cx.update(|window, _| window.toggle_fullscreen());
    frame(cx);
    assert!(!present(cx, "shell-rail"));
    for (direction, kind) in [
        (NavigationDirection::Back, RouteKind::Tracks),
        (NavigationDirection::Forward, RouteKind::Visualizer),
    ] {
        cx.simulate_mouse_down(
            point(px(320.), px(240.)),
            MouseButton::Navigate(direction),
            Modifiers::none(),
        );
        frame(cx);
        assert_eq!(current(&session, cx).kind, kind);
    }
}

#[gpui_kit::test]
fn escape_unwinds_utility_pages_and_stops_at_a_library_tab(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Home), |_| {});
    for kind in [RouteKind::Tracks, RouteKind::Player, RouteKind::Visualizer] {
        go(&session, cx, kind);
    }
    let _other_window = cx.update(|_, cx| gpui_kit::base::GlobalState::register_deferred_popover(cx));
    for expected in [RouteKind::Player, RouteKind::Tracks, RouteKind::Tracks] {
        cx.simulate_keystrokes("escape");
        frame(cx);
        assert_eq!(current(&session, cx), route(expected));
    }
}

#[gpui_kit::test]
fn escape_leaves_a_closed_select_even_with_a_popover_in_another_window(cx: &mut TestAppContext) {
    struct ClosedSelect(gpui_kit::FocusHandle);
    impl Render for ClosedSelect {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            use gpui_kit::InteractiveElement as _;
            div().key_context("Select").track_focus(&self.0).size_full()
        }
    }
    let mut reg = Registry::default();
    register_pages(&mut reg);
    reg.view(RouteKind::Settings, |_, _, window, cx| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.new(|_| ClosedSelect(focus)).into()
    });
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |_| {});
    go(&session, cx, RouteKind::Settings);
    let _other_window = cx.update(|_, cx| gpui_kit::base::GlobalState::register_deferred_popover(cx));
    assert!(cx.update(|window, _| window.context_stack().iter().any(|c| c.contains("Select"))));
    cx.simulate_keystrokes("escape");
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Tracks));
}

#[gpui_kit::test]
fn back_and_forward(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Home), |_| {});

    go(&session, cx, RouteKind::Tracks);
    go(&session, cx, RouteKind::Albums);
    go(&session, cx, RouteKind::Playlists);
    assert!(labelled(&tree_nodes(cx), "Playlists page"));

    let in_page = point(px(640.0), px(400.0));
    cx.simulate_mouse_down(
        in_page,
        MouseButton::Navigate(NavigationDirection::Back),
        Modifiers::default(),
    );
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Albums));
    assert!(labelled(&tree_nodes(cx), "Albums page"));

    cx.simulate_mouse_down(
        in_page,
        MouseButton::Navigate(NavigationDirection::Back),
        Modifiers::default(),
    );
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Tracks));

    cx.simulate_mouse_down(
        in_page,
        MouseButton::Navigate(NavigationDirection::Forward),
        Modifiers::default(),
    );
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Albums));
    assert!(labelled(&tree_nodes(cx), "Albums page"));

    cx.simulate_keystrokes("alt-left");
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Tracks), "Alt+Left goes back");
    assert!(labelled(&tree_nodes(cx), "Tracks page"));

    cx.simulate_keystrokes("alt-left");
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Home));

    cx.simulate_keystrokes("alt-left");
    frame(cx);
    assert_eq!(
        current(&session, cx),
        route(RouteKind::Home),
        "on the first page nothing happens"
    );

    cx.simulate_mouse_down(
        in_page,
        MouseButton::Navigate(NavigationDirection::Forward),
        Modifiers::default(),
    );
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Tracks));
    assert!(labelled(&tree_nodes(cx), "Tracks page"));
}

#[gpui_kit::test]
fn notices_become_toasts(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |_| {});

    session.engine.notice(notice("one", NoticeLevel::Info));
    session.engine.notice(notice("two", NoticeLevel::Error));
    session.engine.notice(notice("three", NoticeLevel::Success));
    session.engine.notice(notice("four", NoticeLevel::Info));
    session.engine.notice(notice("five", NoticeLevel::Warning));
    cx.run_until_parked();
    frame(cx);

    assert_eq!(
        cx.update(|window, cx| window.notifications(cx).len()),
        3,
        "at most three toasts at once"
    );
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, "one"), "{shown:#?}");
    assert!(labelled(&shown, "two"));
    assert!(labelled(&shown, "three"));
    assert!(!labelled(&shown, "four"), "the rest wait their turn");
    assert!(!labelled(&shown, "five"));

    for _ in 0..320 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }
    frame(cx);
    assert_eq!(
        cx.update(|window, cx| window.notifications(cx).len()),
        1,
        "the errors stay, the others go and the waiting ones have gone too"
    );
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, "two"), "the error stays until dismissed");
    assert!(!labelled(&shown, "four"));
    assert!(!labelled(&shown, "five"));

    cx.update(|window, cx| window.clear_notifications(cx));
    frame(cx);
    // It takes a moment until it has slid out.
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    frame(cx);
    assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 0);
}

#[gpui_kit::test]
fn a_notice_names_its_button(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |_| {});
    for key in ["sound.offer", "one"] {
        session.engine.notice(Notice {
            action: Some(Intent::Playback(PlaybackIntent::Pause)),
            ..notice(key, NoticeLevel::Info)
        });
    }
    cx.run_until_parked();
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(button(&shown, "Keep").is_some(), "{shown:#?}");
    assert!(
        button(&shown, "Undo").is_some(),
        "the word for everything without one of its own"
    );
}

fn go_playlists(ui: &UiCx, cx: &mut App) {
    ui.nav.go(route(RouteKind::Playlists), cx);
}

#[gpui_kit::test]
fn requests_are_carried_out(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    reg.command(Command {
        id: "go-playlists",
        title: "shell.nav-playlists",
        section: "test",
        keys: &[],
        widgets: None,
        run: go_playlists,
    });
    let (session, cx) = open(cx, reg, route(RouteKind::Home), |_| {});

    session.engine.request(UiRequest::Open {
        route: route(RouteKind::Albums),
    });
    session.engine.request(UiRequest::Command {
        id: "go-playlists".into(),
        grants: None,
    });
    cx.run_until_parked();
    frame(cx);
    assert_eq!(
        current(&session, cx),
        route(RouteKind::Playlists),
        "requests are carried out one after the other, in order"
    );
    assert!(labelled(&tree_nodes(cx), "Playlists page"));

    session.engine.request(UiRequest::Browse {
        url: Private::new("https://example.com/one"),
        ask: false,
    });
    cx.run_until_parked();
    frame(cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/one"));

    session.engine.request(UiRequest::Browse {
        url: Private::new("https://example.com/two"),
        ask: true,
    });
    cx.run_until_parked();
    frame(cx);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://example.com/one"),
        "it asks before opening"
    );
    assert!(present(cx, "dialog"), "the question is on screen");
    let shown = tree_nodes(cx);
    assert!(button(&shown, "Open").is_some(), "{shown:#?}");
    cx.update(|window, cx| window.press("tab", cx));
    frame(cx);
    cx.update(|window, cx| window.press("enter", cx));
    cx.run_until_parked();
    frame(cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/two"));

    assert_eq!(cx.update(|_, cx| cx.active_window()), None);
    session.engine.request(UiRequest::Raise);
    cx.run_until_parked();
    frame(cx);
    assert_eq!(cx.update(|_, cx| cx.active_window()), Some(session.window));
}

#[gpui_kit::test]
fn widget_commands_need_their_permission(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    au_ui_shell::register(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |engine| {
        engine.set_playback(PlaybackSlice {
            status: PlayStatus::Paused,
            play: 1,
            track: Some(demo_track(false)),
            duration_ms: 240_000,
            ..PlaybackSlice::default()
        });
    });

    session.engine.request(UiRequest::Command {
        id: "like-song".into(),
        grants: Some(vec![Permission::Do { area: "app".into() }]),
    });
    cx.run_until_parked();
    frame(cx);
    assert!(
        action_intents(&session.engine).is_empty(),
        "with do:app alone, liking a song does nothing"
    );
    let refused = t!("shell.command-refused").to_string();
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, &refused), "and it says so: {shown:#?}");

    session.engine.request(UiRequest::Command {
        id: "like-song".into(),
        grants: Some(vec![Permission::Do { area: "library".into() }]),
    });
    cx.run_until_parked();
    frame(cx);
    assert_eq!(
        action_intents(&session.engine),
        vec![Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(vec![TrackId(7)]),
            on: true,
        })]
    );
}

struct AlbumGrid(UiCx);

impl Render for AlbumGrid {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use au_ui_kit::grid::{AlbumSource, CoverGrid};
        div().size_full().child(CoverGrid::new(
            AlbumSource::new(au_contracts::engine::AlbumFilter::All),
            &self.0,
        ))
    }
}

#[gpui_kit::test]
fn grid_arrows_navigate_without_seeking(cx: &mut TestAppContext) {
    use au_contracts::engine::{AlbumFilter, AlbumPage, AlbumSort};
    use au_contracts::model::Album;
    let mut reg = Registry::default();
    reg.view(RouteKind::Albums, |_, ui, _, cx| cx.new(|_| AlbumGrid(ui)).into());
    let (session, cx) = open(cx, reg, route(RouteKind::Albums), |engine| {
        engine.answer(
            Query::Albums {
                filter: AlbumFilter::All,
                sort: AlbumSort::default(),
                offset: 0,
                limit: 200,
            },
            QueryResult::Albums(AlbumPage {
                items: (1..=2)
                    .map(|id| Album {
                        id: AlbumId(id),
                        title: format!("Album {id}"),
                        artist: None,
                        year: None,
                        cover: None,
                        track_count: 1,
                        duration_ms: 60000,
                        compilation: false,
                        added_at: 0,
                    })
                    .collect(),
                total: 2,
                offset: 0,
            }),
        );
    });
    frame(cx);
    cx.update(|window, cx| window.click(("grid-tile", 0usize), cx));
    frame(cx);
    cx.simulate_keystrokes("right");
    frame(cx);
    assert!(action_intents(&session.engine).is_empty());
    assert_eq!(
        cx.update(|window, _| window.try_find(("grid-tile", 1usize)).and_then(|tile| tile.selected())),
        Some(true)
    );
}

#[gpui_kit::test]
fn lobby_space_survives_unrelated_popovers_and_shortcut_dialogs(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    au_ui_shell::register(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Home), |engine| {
        engine.set_playback(paused_slice())
    });
    let retained = cx.update(|_, cx| gpui_kit::base::GlobalState::register_deferred_popover(cx));
    cx.simulate_keystrokes("space");
    frame(cx);
    drop(retained);
    assert_eq!(
        action_intents(&session.engine),
        vec![Intent::Playback(PlaybackIntent::Toggle)]
    );
    cx.simulate_keystrokes("ctrl-/");
    frame(cx);
    assert!(present(cx, "shortcut-vim"));
    assert!(present(cx, "shortcut-normal"));
    cx.simulate_keystrokes("space");
    frame(cx);
    assert_eq!(action_intents(&session.engine).len(), 1, "search field owns Space");
    cx.simulate_keystrokes("escape");
    frame(cx);
    cx.simulate_keystrokes("space");
    frame(cx);
    assert_eq!(
        action_intents(&session.engine),
        vec![Intent::Playback(PlaybackIntent::Toggle); 2]
    );
}

#[gpui_kit::test]
fn space_toggles_playback_unless_typing(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    reg.view(RouteKind::Tracks, typing_page);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |_| {});

    let mut focused = false;
    for _ in 0..32 {
        cx.update(|window, cx| window.focus_next(cx));
        frame(cx);
        let tree = tree(cx);
        let Some(active) = tree["gpui_focus"].as_str() else {
            continue;
        };
        let is_input = tree["nodes"]
            .as_object()
            .and_then(|all| all.get(active))
            .is_some_and(|node| node["aria"]["role"].as_str() == Some("TextInput"));
        if is_input {
            focused = true;
            break;
        }
    }
    assert!(focused, "a text field can be focused");

    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    assert!(
        action_intents(&session.engine).is_empty(),
        "a space in a text field types a space"
    );

    cx.update(|window, cx| window.focus_next(cx));
    frame(cx);
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    assert_eq!(
        action_intents(&session.engine),
        vec![Intent::Playback(PlaybackIntent::Toggle)]
    );
}

#[gpui_kit::test]
fn window_place_is_restored_or_centred(cx: &mut TestAppContext) {
    cx.update(au_ui_kit::init);
    let engine = FakeEngine::new();
    let ui = cx.update(|cx| UiCx {
        engine: engine.clone(),
        nav: Nav::new(home(), cx),
    });
    let display = cx
        .update(|cx| {
            let display: std::rc::Rc<dyn PlatformDisplay> = cx.primary_display()?;
            display.uuid().ok().map(|id| id.to_string())
        })
        .expect("the test display has a uuid");

    let put = |place: Value| {
        let mut values = BTreeMap::new();
        values.insert(SettingKey::Ui("window".into()), place);
        engine.set_settings(SettingsSlice {
            values: Arc::new(values),
            ..SettingsSlice::default()
        });
    };

    put(serde_json::json!({
        "x": 100.0,
        "y": 120.0,
        "width": 1000.0,
        "height": 640.0,
        "maximized": false,
        "display": display,
    }));
    let bounds = cx
        .update(|cx| window_options(&ui, cx).window_bounds)
        .expect("there are bounds");
    assert_eq!(
        bounds,
        WindowBounds::Windowed(Bounds::new(
            point(px(100.0), px(120.0)),
            Size {
                width: px(1000.0),
                height: px(640.0),
            },
        )),
        "the same monitor puts it where it was"
    );

    // The ID still exists after rearranging displays, but the old title bar is unreachable.
    for (x, y) in [(5000.0, 0.0), (100.0, -500.0), (-995.0, 100.0)] {
        put(serde_json::json!({"x": x, "y": y, "width": 1000.0, "height": 640.0, "display": display}));
        cx.update(|cx| {
            let expected = Bounds::centered(
                None,
                Size {
                    width: px(1000.0),
                    height: px(640.0),
                },
                cx,
            );
            assert_eq!(
                window_options(&ui, cx).window_bounds,
                Some(WindowBounds::Windowed(expected))
            );
        });
    }

    put(serde_json::json!({
        "x": 5000.0,
        "y": 5000.0,
        "width": 1000.0,
        "height": 640.0,
        "maximized": true,
        "display": "a-monitor-that-is-gone",
    }));
    let bounds = cx
        .update(|cx| window_options(&ui, cx).window_bounds)
        .expect("there are bounds");
    let expected = cx.update(|cx| {
        Bounds::centered(
            None,
            Size {
                width: px(1000.0),
                height: px(640.0),
            },
            cx,
        )
    });
    assert_eq!(
        bounds,
        WindowBounds::Maximized(expected),
        "a monitor that is gone puts it in the middle of the main one"
    );
}

#[gpui_kit::test]
fn shell_sends_system_appearance(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, _cx) = open(cx, reg, route(RouteKind::Tracks), |_| {});
    assert_eq!(
        session.engine.intents(),
        vec![Intent::Theme(ThemeIntent::SystemLooks { dark: false })],
        "a new window reports the system light/dark appearance once"
    );
}

#[gpui_kit::test]
fn player_opens_from_player_bar(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |engine| {
        engine.set_playback(paused_slice());
    });

    let shown = tree_nodes(cx);
    for expected in [
        "Lobby",
        "Songs",
        "Albums",
        "Artists",
        "Playlists",
        "Search",
        "Mixes",
        "Downloads",
        "Sources",
    ] {
        assert!(button(&shown, expected).is_some(), "rail keeps {expected}");
    }

    let cover_at = center_of(cx, "shell-open-player");
    cx.simulate_click(cover_at, Modifiers::none());
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Player));
    assert!(!present(cx, "shell-player-bar"));

    go(&session, cx, RouteKind::Tracks);
    let meta_at = center_of(cx, "shell-open-player-meta");
    cx.simulate_click(meta_at, Modifiers::none());
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Player));

    go(&session, cx, RouteKind::Tracks);
    let group = bounds_of(cx, "shell-now-playing");
    let cover = bounds_of(cx, "shell-open-player");
    let meta = bounds_of(cx, "shell-open-player-meta");
    let gap = point((cover.right() + meta.left()) * 0.5, group.center().y);
    let padding = point(group.left() + px(1.), group.center().y);
    cx.simulate_mouse_down(padding, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(gap, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(gap, MouseButton::Left, Modifiers::none());
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Tracks));

    for at in [gap, padding, point(meta.center().x, meta.bottom() - px(4.))] {
        cx.simulate_click(at, Modifiers::none());
        frame(cx);
        assert_eq!(current(&session, cx), route(RouteKind::Player), "click at {at:?}");
        go(&session, cx, RouteKind::Tracks);
    }

    cx.simulate_mouse_down(meta_at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(meta_at, MouseButton::Right, Modifiers::none());
    frame(cx);
    assert_eq!(current(&session, cx), route(RouteKind::Tracks));
    assert!(tree_nodes(cx).iter().any(|node| node["aria"]["label"] == "Play next"));
}

fn sample_backdrop() -> Vec<u8> {
    let side = 256_u32;
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let colour = if x + y / 4 < 140 {
                [214_u8, 72, 138, 255]
            } else {
                [76_u8, 210, 168, 255]
            };
            pixels.extend_from_slice(&colour);
        }
    }
    pixels
}

#[test]
fn library_and_shortcuts_in_the_desktop_frame() {
    use au_contracts::engine::{SourceState, SourceStatus, SourcesSlice};
    use au_contracts::ids::SourceId;
    use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
    // The desktop frame uses the host's window controls and scrollbar placement.
    let shortcuts = if cfg!(target_os = "linux") {
        "shortcuts-linux"
    } else {
        "shortcuts"
    };
    for (name, kind) in [("sources", RouteKind::Sources), (shortcuts, RouteKind::Settings)] {
        shot(&format!("shell/{name}"), DESKTOP, ThemeMode::Dark, move |_, cx| {
            let engine = FakeEngine::new();
            engine.set_playback(paused_slice());
            let source = |id, kind, name: &str, tracks| SourceStatus {
                config: SourceConfig {
                    id: SourceId(id),
                    name: name.into(),
                    kind,
                    base_url: None,
                    enabled: true,
                    username: None,
                    priority: 1,
                    options: json!({}),
                },
                capabilities: Capabilities::INDEXABLE,
                tracks,
                state: SourceState::Idle,
                last_sync_at: None,
            };
            engine.set_sources(SourcesSlice {
                sources: vec![
                    source(1, SourceKind::Local, "Music", 423),
                    source(2, SourceKind::Subsonic, "Home library", 1932),
                    source(3, SourceKind::Jellyfin, "Concerts", 64),
                ],
                ..Default::default()
            });
            let mut destination = route(kind);
            if kind == RouteKind::Settings {
                destination.text = Some("shortcuts".into());
            }
            let ui = UiCx {
                engine,
                nav: Nav::new(destination, cx),
            };
            ui.share(cx);
            let mut reg = Registry::default();
            au_ui_shell::register(&mut reg);
            cx.new(|_| Shell::new(ui, reg)).into()
        });
    }
}

#[test]
fn floating_bar_and_shortcut_panel() {
    for (name, panel) in [("floating", false), ("shortcut-panel", true)] {
        au_ui_kit::testing::shot_after(
            &format!("shell/{name}"),
            DESKTOP,
            ThemeMode::Dark,
            move |_, cx| {
                let engine = FakeEngine::new();
                engine.set_playback(paused_slice());
                let mut settings = SettingsSlice::default();
                Arc::make_mut(&mut settings.values)
                    .insert(SettingKey::Ui("player-bar".into()), json!({"style":"floating"}));
                engine.set_settings(settings);
                let ui = UiCx {
                    engine,
                    nav: Nav::new(route(RouteKind::Sources), cx),
                };
                ui.share(cx);
                let mut reg = Registry::default();
                au_ui_shell::register(&mut reg);
                cx.new(|_| Shell::new(ui, reg)).into()
            },
            move |window, cx| {
                if panel {
                    window.press("ctrl-/", cx);
                }
            },
        );
    }
}

#[test]
fn shell_looks_right() {
    for (name, mode) in [
        ("light", ThemeMode::Light),
        ("dark", ThemeMode::Dark),
        ("black", ThemeMode::Amoled),
    ] {
        let engine = FakeEngine::new();
        engine.set_playback(paused_slice());
        shot(&format!("shell/{name}"), DESKTOP, mode, move |_window, cx| {
            let ui = UiCx {
                engine: engine.clone(),
                nav: Nav::new(route(RouteKind::Tracks), cx),
            };
            ui.share(cx);
            let mut reg = Registry::default();
            register_pages(&mut reg);
            au_ui_shell::register(&mut reg);
            cx.new(|_| Shell::new(ui, reg)).into()
        });
    }

    for (name, size, mode) in [
        ("player-dark", DESKTOP, ThemeMode::Dark),
        ("player-light", DESKTOP, ThemeMode::Light),
        (
            "player-phone-dark",
            Size {
                width: px(420.0),
                height: px(800.0),
            },
            ThemeMode::Dark,
        ),
    ] {
        let engine = FakeEngine::new();
        engine.set_playback(paused_slice());
        shot(&format!("shell/{name}"), size, mode, move |_window, cx| {
            let base = theme(mode);
            let slice = au_contracts::engine::ThemeSlice {
                backdrop: Some(au_contracts::ids::CoverId(41)),
                ..base
            };
            set_theme(&slice, cx);
            au_ui_kit::backdrop::set_image_rgba(au_contracts::ids::CoverId(41), 256, 256, sample_backdrop(), cx);
            let ui = UiCx {
                engine: engine.clone(),
                nav: Nav::new(route(RouteKind::Player), cx),
            };
            ui.share(cx);
            let mut reg = Registry::default();
            register_pages(&mut reg);
            au_ui_shell::register(&mut reg);
            cx.new(|_| Shell::new(ui, reg)).into()
        });
    }
}

#[gpui_kit::test]
fn the_sidebar_opens_and_closes(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    au_ui_shell::register(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |engine| {
        engine.set_playback(paused_slice());
    });
    let settled = |cx: &mut VisualTestContext| {
        for _ in 0..60 {
            cx.executor().advance_clock(Duration::from_millis(16));
            frame(cx);
        }
        width_of(bounds_of(cx, "shell-rail"))
    };
    let press = |cx: &mut VisualTestContext, name: &str| {
        let found = tree_nodes(cx);
        assert!(button(&found, name).is_some(), "{name}");
        cx.update(|_, cx| assert!(Registry::run("sidebar", None, &session.ui, cx).is_ok()));
    };
    press(cx, "Open the sidebar");
    // Its place is taken at once, so that the page beside it is laid out once.
    frame(cx);
    assert!((width_of(bounds_of(cx, "shell-rail")) - 220.0).abs() < 1.0);
    assert!((settled(cx) - 220.0).abs() < 1.0);
    let first = bounds_of(cx, ("shell-nav", 0_usize));
    assert!(width_of(first) > 180.0, "the full row is clickable");
    for i in 1..9usize {
        let item = bounds_of(cx, ("shell-nav", i));
        assert_eq!((item.left(), item.right()), (first.left(), first.right()));
    }
    cx.simulate_resize(Size {
        width: px(900.0),
        height: px(800.0),
    });
    frame(cx);
    assert!((width_of(bounds_of(cx, "shell-rail")) - 56.0).abs() < 1.0);
    cx.simulate_resize(DESKTOP);
    frame(cx);
    press(cx, "Close the sidebar");
    assert!((settled(cx) - 56.0).abs() < 1.0);
    let icon = bounds_of(cx, ("shell-nav", 0_usize));
    assert!((icon.center().x - bounds_of(cx, "shell-rail").center().x).abs() <= px(1.));
    assert!(width_of(icon) < 56.);
}

#[gpui_kit::test]
fn the_sidebar_holds_playlists_and_what_was_played(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    au_ui_shell::register(&mut reg);
    let list = |id: i64, at: i64| Playlist {
        id: PlaylistId(id),
        name: format!("List {id}"),
        kind: PlaylistKind::Manual,
        track_count: 3,
        duration_ms: 0,
        cover: None,
        source: None,
        sync: SyncState::LocalOnly,
        updated_at: at,
        rules: None,
    };
    let played = |id: i64, album: i64| {
        let mut track = demo_track(false);
        track.id = TrackId(id);
        track.album = Some(AlbumRef {
            id: AlbumId(album),
            title: format!("Album {album}"),
        });
        RecentItem {
            at: id,
            album: None,
            track: Some(track),
        }
    };
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |engine| {
        engine.answer(Query::Playlists, QueryResult::Playlists(vec![list(1, 10), list(2, 20)]));
        engine.answer(
            Query::Recent {
                what: RecentKind::Played,
                limit: 40,
            },
            QueryResult::Recent(vec![played(1, 7), played(2, 7), played(3, 8)]),
        );
    });
    let mut colors = theme(ThemeMode::Dark);
    colors.reduce_motion = false;
    session.engine.set_theme(colors);
    frame(cx);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    let column = bounds_of(cx, "shell-rail").center().x;
    for opening in [true, false, true] {
        cx.update(|_, cx| assert!(Registry::run("sidebar", None, &session.ui, cx).is_ok()));
        frame(cx);
        let mut moving = false;
        for _ in 0..30 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            frame(cx);
            let width = width_of(bounds_of(cx, ("shell-nav", 0_usize)));
            moving |= (50.0..180.0).contains(&width);
            for x in [
                center_of(cx, ("shell-nav-icon", 0_usize)).x,
                center_of(cx, ("shell-playlist-art", 2_u64)).x,
                center_of(cx, ("shell-album-art", 7_u64)).x,
            ] {
                assert!((x - column).abs() <= px(1.), "icon moved to {x:?} at width {width}");
            }
        }
        assert!(moving, "sample the rail between its two resting widths");
        assert_eq!(present(cx, ("shell-playlist-detail", 1_u64)), opening);
    }
    let shown = tree_nodes(cx); // no two texts may have one name
    assert!(labelled(&shown, "Recently played albums"));
    assert!(present(cx, ("shell-playlist-detail", 1_u64)));
    assert!(present(cx, ("shell-album-detail", 7_u64)));
    session.engine.set_settings(SettingsSlice {
        values: Arc::new(BTreeMap::from([(
            SettingKey::Ui("sidebar.details".into()),
            json!(false),
        )])),
        ..Default::default()
    });
    frame(cx);
    assert!(!present(cx, ("shell-playlist-detail", 1_u64)));
    assert!(!present(cx, ("shell-album-detail", 7_u64)));
    let newer = top_of(bounds_of(cx, ("shell-playlist", 2_u64)));
    assert!(
        newer < top_of(bounds_of(cx, ("shell-playlist", 1_u64))),
        "the one changed last is first"
    );
    assert!(present(cx, ("shell-album", 7_u64)) && present(cx, ("shell-album", 8_u64)));
    let at = center_of(cx, ("shell-playlist", 1_u64));
    cx.simulate_click(at, Modifiers::none());
    frame(cx);
    assert_eq!(current(&session, cx).kind, RouteKind::Playlist);
    assert_eq!(current(&session, cx).id, Some(1));
}

#[gpui_kit::test]
fn zoom_goes_in_steps(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    au_ui_shell::register(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |_| {});
    let run = |cx: &mut VisualTestContext, id: &str, now: f32| {
        session.engine.set_settings(SettingsSlice {
            values: Arc::new(BTreeMap::from([(SettingKey::Ui("zoom".into()), json!(now))])),
            ..SettingsSlice::default()
        });
        cx.update(|_, cx| assert!(Registry::run(id, None, &session.ui, cx).is_ok()));
        session.engine.intents().pop()
    };
    let key = || SettingKey::Ui("zoom".into());
    let set = |value: f32| {
        Some(Intent::Settings(SettingsIntent::Set {
            key: key(),
            value: json!(value),
        }))
    };
    assert_eq!(run(cx, "zoom-in", 1.0), set(1.1));
    assert_eq!(run(cx, "zoom-in", 2.5), set(2.5));
    assert_eq!(run(cx, "zoom-out", 1.0), set(0.9));
    let reset = Some(Intent::Settings(SettingsIntent::Reset { key: key() }));
    assert_eq!(run(cx, "zoom-out", 1.1), reset);
    assert_eq!(run(cx, "zoom-reset", 1.5), reset);
}

/// A page that types into the search box of the window.
struct SearchingPage {
    input: Entity<InputState>,
}

impl Render for SearchingPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let own = (!top_field::hosted(cx)).then(|| field(&self.input, "Find").id("own-field"));
        div().size_full().p_6().children(own)
    }
}

#[gpui_kit::test]
fn one_search_box_for_the_search_page(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    au_ui_shell::keymap::register(&mut reg);
    reg.view(RouteKind::Albums, page);
    reg.view(RouteKind::Search, |_, _, window, cx| {
        let input = field_state("Find", window, cx);
        top_field::offer(&input, "Find".into(), cx);
        cx.new(|_| SearchingPage { input }).into()
    });
    let (session, cx) = open(cx, reg, route(RouteKind::Search), |engine| {
        let mut settings = SettingsSlice::default();
        Arc::make_mut(&mut settings.values).insert(SettingKey::Ui("shortcuts".into()), json!({"search": "ctrl-j"}));
        engine.set_settings(settings);
    });
    frame(cx);
    let there = |cx: &mut VisualTestContext, id: &'static str| cx.update(|window, _| window.try_find(id).is_some());
    assert!(!there(cx, "own-field"), "the title bar has it");

    let place = cx.update(|window, _| window.find("shell-search").bounds().center());
    cx.simulate_click(place, Modifiers::none());
    cx.simulate_input("rain");
    frame(cx);
    let typed = cx.update(|_, cx| top_field::offered(cx).map(|(input, _)| input.read(cx).value().to_string()));
    assert_eq!(typed.as_deref(), Some("rain"));

    cx.update(|window, cx| window.blur(cx));
    frame(cx);
    cx.simulate_keystrokes("ctrl-j");
    frame(cx);
    cx.simulate_input("sun");
    frame(cx);
    let typed = cx.update(|_, cx| top_field::offered(cx).map(|(input, _)| input.read(cx).value().to_string()));
    assert_eq!(
        typed.as_deref(),
        Some("sun"),
        "the remapped key selects the current query"
    );

    // A narrow window has no room for it at the top.
    cx.simulate_resize(gpui_kit::size(px(400.0), px(800.0)));
    frame(cx);
    assert!(there(cx, "own-field"));

    // Other pages open library search in that same spot.
    cx.simulate_resize(DESKTOP);
    cx.update(|_, cx| session.ui.nav.go(route(RouteKind::Albums), cx));
    frame(cx);
    let name: gpui_kit::SharedString = t!("shell.search-bar");
    let tree = cx.update(|window, _| window.debug_a11y_tree_json()).unwrap_or_default();
    assert!(there(cx, "shell-search") && (tree.is_empty() || tree.contains(name.as_ref())));
    let place = cx.update(|window, _| window.find("shell-search").bounds().center());
    cx.simulate_click(place, Modifiers::none());
    frame(cx);
    assert_eq!(cx.update(|_, cx| session.ui.nav.current(cx).kind), RouteKind::Search);
}

#[gpui_kit::test]
fn unknown_duration_keeps_elapsed_time_and_an_inactive_track(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (_, cx) = open(cx, reg, route(RouteKind::Tracks), |engine| {
        engine.set_playback(PlaybackSlice {
            duration_ms: 0,
            ..paused_slice()
        });
    });
    let shown = tree_nodes(cx);
    assert!(labelled(&shown, "1:02"));
    assert!(labelled(&shown, "–:––"));
    assert!(bounds_of(cx, "shell-seek-empty").size.width > px(100.0));
    assert!(slider(&shown, "Seek").is_none());
}

#[gpui_kit::test]
fn moving_muted_volume_keeps_the_level_until_adjusted_then_unmutes(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |engine| {
        let mut slice = paused_slice();
        slice.dsp.muted = true;
        engine.set_playback(slice);
    });
    let shown = tree_nodes(cx);
    let volume = slider(&shown, "Volume").expect("the volume slider");
    assert_eq!(volume["aria"]["numeric_value"].as_f64(), Some(80.0));
    let at = center_of(cx, "shell-volume-slot");
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    frame(cx);
    let intents = action_intents(&session.engine);
    assert!(intents.iter().any(
        |intent| matches!(intent, Intent::Playback(PlaybackIntent::SetVolume { value }) if (value - 0.5).abs() < 0.05)
    ));
    assert!(intents.contains(&Intent::Playback(PlaybackIntent::SetMuted { on: false })));
}

#[gpui_kit::test]
fn volume_arrow_does_not_seek_the_song(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    au_ui_shell::register(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |engine| {
        engine.set_playback(paused_slice());
    });
    for _ in 0..48 {
        cx.update(|window, cx| window.focus_next(cx));
        frame(cx);
        let tree = tree(cx);
        if let Some(active) = tree["gpui_focus"].as_str()
            && tree["nodes"][active]["aria"]["role"] == "Slider"
            && tree["nodes"][active]["aria"]["label"] == "Volume"
        {
            cx.simulate_keystrokes("right");
            frame(cx);
            assert!(
                matches!(action_intents(&session.engine).as_slice(), [Intent::Playback(PlaybackIntent::SetVolume { value })] if *value > 0.8)
            );
            cx.simulate_keystrokes("space");
            frame(cx);
            assert_eq!(
                action_intents(&session.engine).last(),
                Some(&Intent::Playback(PlaybackIntent::Toggle))
            );
            cx.simulate_keystrokes("v");
            frame(cx);
            assert_eq!(current(&session, cx).kind, RouteKind::Visualizer);
            return;
        }
    }
    panic!("the volume slider should be reachable with Tab");
}

#[gpui_kit::test]
fn changing_tracks_cancels_a_held_seek(cx: &mut TestAppContext) {
    let mut reg = Registry::default();
    register_pages(&mut reg);
    let (session, cx) = open(cx, reg, route(RouteKind::Tracks), |engine| {
        engine.set_playback(paused_slice());
    });
    let at = center_of(cx, "shell-seek-slot");
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    frame(cx);
    session.engine.set_playback(PlaybackSlice {
        play: 5,
        position_ms: 4_000,
        ..paused_slice()
    });
    frame(cx);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    frame(cx);
    assert!(labelled(&tree_nodes(cx), "0:04"));
    assert!(
        !action_intents(&session.engine)
            .iter()
            .any(|intent| matches!(intent, Intent::Playback(PlaybackIntent::SeekTo { .. })))
    );
}

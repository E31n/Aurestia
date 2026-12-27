#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{PlayStatus, PlaybackSlice, SettingsSlice, ThemeSlice};
use au_contracts::ids::TrackId;
use au_contracts::model::{Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::motion::Category;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme};
use au_ui_shell::window::Shell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext, Context, InteractiveElement as _, IntoElement, Modifiers, MouseButton, Pixels, Point, Render, Styled,
    TestAppContext, TestSupportExt as _, VisualTestContext, Window, div,
};

struct Page;

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().id("motion-page").test_support().size_full()
    }
}

fn route(kind: RouteKind) -> Route {
    Route {
        kind,
        id: None,
        text: None,
    }
}

fn paused(id: u32) -> PlaybackSlice {
    PlaybackSlice {
        play: u64::from(id),
        status: PlayStatus::Paused,
        track: Some(Track {
            id: TrackId(i64::from(id)),
            title: "Test track".into(),
            artists: Vec::new(),
            album: None,
            disc_no: None,
            track_no: None,
            year: None,
            genres: Vec::new(),
            duration_ms: 120_000,
            cover: None,
            versions: Vec::new(),
            state: TrackState::default(),
            trim: Trim::default(),
            bpm: None,
            key: None,
        }),
        duration_ms: 120_000,
        ..PlaybackSlice::default()
    }
}

fn open(cx: &mut TestAppContext) -> (Nav, Arc<FakeEngine>, &mut VisualTestContext) {
    let engine = FakeEngine::new();
    engine.set_playback(paused(1));
    let colors = ThemeSlice {
        reduce_motion: false,
        ..theme(ThemeMode::Dark)
    };
    engine.set_theme(colors.clone());
    let ui = cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&colors, cx);
        cx.set_reduce_motion(false);
        let ui = UiCx {
            engine: engine.clone(),
            nav: Nav::new(route(RouteKind::Tracks), cx),
        };
        ui.share(cx);
        ui
    });
    let nav = ui.nav.clone();
    let mut reg = Registry::default();
    for kind in [
        RouteKind::Tracks,
        RouteKind::Albums,
        RouteKind::Album,
        RouteKind::Player,
        RouteKind::Search,
    ] {
        reg.view(kind, |_, _, _, cx| cx.new(|_| Page).into());
    }
    let (_, cx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|_| Shell::new(ui, reg));
        Root::new(shell, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    frame(cx, 0);
    (nav, engine, cx)
}

fn frame(cx: &mut VisualTestContext, ms: u64) -> usize {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
    cx.update(|window, cx| {
        let requested = window.simulate_next_frame(cx);
        window.refresh();
        window.draw(cx).clear(cx);
        requested
    })
}

fn origin(cx: &mut VisualTestContext, id: &'static str) -> Point<Pixels> {
    cx.update(|window, _| window.find(id).bounds().origin)
}

#[gpui_kit::test]
fn visits_move_in_opposite_directions_and_stop(cx: &mut TestAppContext) {
    let (nav, _, cx) = open(cx);
    let rest = origin(cx, "motion-page");
    cx.update(|_, cx| nav.go(route(RouteKind::Albums), cx));
    frame(cx, 0);
    assert_eq!(origin(cx, "motion-page"), rest, "Albums is a peer of Songs");
    frame(cx, 1000);
    cx.update(|_, cx| nav.go(route(RouteKind::Album), cx));
    frame(cx, 0);
    let start = origin(cx, "motion-page");
    assert!(start.x > rest.x);
    assert!(frame(cx, 90) > 0);
    let mid = origin(cx, "motion-page");
    assert!(rest.x < mid.x && mid.x < start.x);
    frame(cx, 1000);
    assert_eq!(origin(cx, "motion-page"), rest);
    cx.update(|_, cx| nav.go(route(RouteKind::Album), cx));
    assert_eq!(frame(cx, 0), 0, "a settled page needs no frames");
    assert_eq!(origin(cx, "motion-page"), rest);
    cx.update(|_, cx| nav.back(cx));
    frame(cx, 0);
    assert!(origin(cx, "motion-page").x < rest.x);
    cx.update(|_, cx| nav.go(route(RouteKind::Search), cx));
    frame(cx, 0);
    assert_eq!(origin(cx, "motion-page"), rest, "peer destinations have no direction");
}

#[gpui_kit::test]
fn navigation_can_stop_mid_visit_without_disabling_the_player(cx: &mut TestAppContext) {
    let (nav, engine, cx) = open(cx);
    let rest = origin(cx, "motion-page");
    cx.update(|_, cx| nav.go(route(RouteKind::Album), cx));
    frame(cx, 0);
    assert!(origin(cx, "motion-page").x > rest.x);
    engine.set_settings(SettingsSlice {
        values: Arc::new([(Category::Navigation.key(), false.into())].into()),
        logins: Vec::new(),
    });
    frame(cx, 40);
    assert_eq!(origin(cx, "motion-page"), rest);
    assert_eq!(frame(cx, 40), 0);
    cx.update(|_, cx| {
        assert!(!Category::Navigation.enabled(cx));
        assert!(Category::Player.enabled(cx));
        nav.back(cx);
    });
    frame(cx, 0);
    assert_eq!(origin(cx, "motion-page"), rest);
    engine.set_settings(SettingsSlice {
        values: Arc::default(),
        logins: Vec::new(),
    });
    frame(cx, 0);
    assert_eq!(frame(cx, 40), 0, "no replay on reset");
    cx.update(|_, cx| nav.go(route(RouteKind::Album), cx));
    frame(cx, 0);
    assert!(origin(cx, "motion-page").x > rest.x);
}

#[gpui_kit::test]
fn player_rises_and_reduced_motion_cancels_in_flight(cx: &mut TestAppContext) {
    let (nav, engine, cx) = open(cx);
    let rest = origin(cx, "motion-page");
    cx.update(|_, cx| nav.go(route(RouteKind::Player), cx));
    frame(cx, 0);
    assert!(origin(cx, "motion-page").y > rest.y);
    engine.set_theme(theme(ThemeMode::Dark));
    frame(cx, 25);
    assert_eq!(origin(cx, "motion-page"), rest);
    cx.update(|_, cx| nav.back(cx));
    frame(cx, 0);
    assert_eq!(origin(cx, "motion-page"), rest);
    engine.set_theme(ThemeSlice {
        reduce_motion: false,
        ..theme(ThemeMode::Dark)
    });
    frame(cx, 25);
    assert_eq!(origin(cx, "motion-page"), rest);
    cx.update(|_, cx| nav.go(route(RouteKind::Player), cx));
    frame(cx, 0);
    assert!(origin(cx, "motion-page").y > rest.y, "a new visit can move again");
}

#[gpui_kit::test]
fn transport_feedback_keeps_its_target_and_stops_when_disabled(cx: &mut TestAppContext) {
    let (_, engine, cx) = open(cx);
    let bounds = |cx: &mut VisualTestContext| cx.update(|window, _| window.find("shell-play-slot").bounds());
    let rest = bounds(cx);
    let at = rest.center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    frame(cx, 0);
    assert!(frame(cx, 60) > 0, "hover starts the icon spring");
    assert_eq!(bounds(cx), rest);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    frame(cx, 0);
    assert!(frame(cx, 40) > 0);
    assert_eq!(bounds(cx), rest);
    engine.set_theme(theme(ThemeMode::Dark));
    frame(cx, 0);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    frame(cx, 0);
    assert_eq!(frame(cx, 40), 0);
    assert_eq!(bounds(cx), rest);
}

#[gpui_kit::test]
fn track_identity_drives_the_strip_without_moving_transport(cx: &mut TestAppContext) {
    let (_, engine, cx) = open(cx);
    let rest = origin(cx, "shell-open-player-meta");
    let button = origin(cx, "shell-play-slot");
    let cover = origin(cx, "shell-open-player");
    engine.set_playback(paused(3));
    frame(cx, 0);
    assert!(origin(cx, "shell-open-player-meta").y > rest.y);
    assert_eq!(origin(cx, "shell-play-slot"), button);
    assert_eq!(origin(cx, "shell-open-player"), cover);
    frame(cx, 1000);
    assert_eq!(origin(cx, "shell-open-player-meta"), rest);
    engine.set_playback(PlaybackSlice {
        position_ms: 2000,
        play: 4,
        ..paused(3)
    });
    assert_eq!(frame(cx, 0), 0, "a paused track needs no frames");
    assert_eq!(origin(cx, "shell-open-player-meta"), rest);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    engine.set_playback(paused(5));
    frame(cx, 0);
    assert_eq!(origin(cx, "shell-open-player-meta"), rest);
}

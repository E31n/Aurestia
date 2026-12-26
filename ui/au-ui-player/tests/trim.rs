//! Trimming on the player page through the same controls and clock as playback.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{Intent, LibraryIntent, PlayStatus, PlaybackIntent, PlaybackSlice, Query, QueryResult};
use au_contracts::ids::{ArtistId, TrackId};
use au_contracts::model::{ArtistRef, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, ElementId, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext, point, px};
use serde_json::Value;

const START: (&str, usize) = ("now-playing-trim", 0);
const END: (&str, usize) = ("now-playing-trim", 1);

fn playback(trim: Trim) -> PlaybackSlice {
    PlaybackSlice {
        track: Some(Track {
            id: TrackId(7),
            title: "First Light".into(),
            artists: vec![ArtistRef {
                id: ArtistId(1),
                name: "The Testers".into(),
            }],
            album: None,
            disc_no: None,
            track_no: None,
            year: None,
            genres: Vec::new(),
            duration_ms: 120_000,
            cover: None,
            versions: Vec::new(),
            state: TrackState::default(),
            trim,
            bpm: None,
            key: None,
        }),
        play: 4,
        status: PlayStatus::Paused,
        position_ms: 42_350,
        duration_ms: 120_000,
        ..PlaybackSlice::default()
    }
}

fn frame(view: &mut VisualTestContext) {
    view.run_until_parked();
    view.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn open(cx: &mut TestAppContext, slice: PlaybackSlice) -> (Arc<FakeEngine>, Nav, &mut VisualTestContext) {
    let engine = FakeEngine::new();
    engine.set_playback(slice);
    engine.answer(
        Query::Waveform { track: TrackId(7) },
        QueryResult::Waveform(vec![128; 400]),
    );
    let route = Route {
        kind: RouteKind::Player,
        id: None,
        text: None,
    };
    let ui = cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
        let mut registry = Registry::default();
        au_ui_player::now_playing::register(&mut registry);
        registry.install(cx);
        let ui = UiCx {
            engine: engine.clone(),
            nav: Nav::new(route.clone(), cx),
        };
        ui.share(cx);
        ui
    });
    let nav = ui.nav.clone();
    let (_, view) = cx.add_window_view(|window, cx| {
        let page = Registry::open(route, &ui, window, cx);
        Root::new(page, window, cx)
    });
    view.simulate_resize(DESKTOP);
    frame(view);
    frame(view);
    (engine, nav, view)
}

fn present(view: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    view.update(|window, _| window.try_find(id).is_some())
}

fn bounds_of(view: &mut VisualTestContext, id: impl Into<ElementId>) -> Bounds<Pixels> {
    view.update(|window, _| window.find(id).bounds())
}

fn click(view: &mut VisualTestContext, id: impl Into<ElementId>) {
    view.update(|window, cx| window.click(id, cx));
    frame(view);
}

fn nodes(view: &mut VisualTestContext) -> Vec<Value> {
    view.simulate_accessibility_activation();
    frame(view);
    let tree: Value = view
        .update(|window, _| window.debug_a11y_tree_json())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    let Some(nodes) = tree["nodes"].as_object() else {
        panic!("the player has no accessible nodes")
    };
    nodes.values().map(|node| node["aria"].clone()).collect()
}

fn more(view: &mut VisualTestContext) -> Vec<Value> {
    click(view, "now-playing-more");
    frame(view);
    nodes(view)
}

fn choose(view: &mut VisualTestContext, keys: &str) {
    view.simulate_keystrokes(keys);
    frame(view);
    view.simulate_keystrokes("enter");
    frame(view);
    frame(view);
}

fn edit(view: &mut VisualTestContext) {
    let menu = more(view);
    assert!(menu.iter().any(|item| item["label"] == "Trim song"));
    choose(view, "down down down down");
    assert!(present(view, "now-playing-trim-row"));
}

fn saved(trim: Trim) -> Intent {
    Intent::Library(LibraryIntent::SetTrim {
        track: TrackId(7),
        trim,
    })
}

#[gpui_kit::test]
fn dragging_keeps_the_waveform_and_saves_once(cx: &mut TestAppContext) {
    let (engine, _, view) = open(cx, playback(Trim::default()));
    let height = bounds_of(view, "now-playing-track").size.height;
    edit(view);
    assert!(present(view, "au-seek-waveform"));
    assert!(!present(view, "trim-whole"));
    click(view, "trim-save");
    assert!(engine.intents().is_empty());
    let bar = bounds_of(view, "now-playing-track");
    assert_eq!(bar.size.height, height);
    let handle = bounds_of(view, START);
    assert!(handle.size.width >= px(24.0));
    let at = handle.center();
    let to = point(at.x + bar.size.width * 0.25, at.y);
    view.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    view.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    frame(view);
    view.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    frame(view);
    assert!(present(view, "trim-whole"));
    assert!(engine.intents().is_empty());
    click(view, "trim-save");
    assert_eq!(
        engine.intents(),
        [saved(Trim {
            start_ms: 30_000,
            end_ms: None
        })]
    );
    assert!(!present(view, "now-playing-trim-row"));
}

#[gpui_kit::test]
fn keys_and_playhead_marks_leave_five_seconds(cx: &mut TestAppContext) {
    let (engine, _, view) = open(cx, playback(Trim::default()));
    edit(view);
    click(view, "trim-start-here");
    click(view, START);
    view.simulate_keystrokes("right shift-right");
    frame(view);
    click(view, END);
    view.simulate_keystrokes("home");
    frame(view);
    let tree = nodes(view);
    for (name, time) in [("Start", "0:43.4"), ("End", "0:48.4")] {
        assert!(
            tree.iter()
                .any(|node| node["role"] == "Slider" && node["label"] == name && node["value"] == time)
        );
    }
    click(view, "trim-end-here");
    click(view, "trim-save");
    assert_eq!(
        engine.intents(),
        [saved(Trim {
            start_ms: 43_450,
            end_ms: Some(48_450)
        })]
    );
}

#[gpui_kit::test]
fn escape_cancel_navigation_and_a_new_song_discard_the_marks(cx: &mut TestAppContext) {
    let (engine, nav, view) = open(cx, playback(Trim::default()));
    edit(view);
    click(view, "trim-start-here");
    view.simulate_keystrokes("escape");
    frame(view);
    assert!(!present(view, "now-playing-trim-row"));
    edit(view);
    click(view, "trim-end-here");
    click(view, "trim-cancel");
    assert!(!present(view, "now-playing-trim-row"));
    edit(view);
    click(view, "trim-start-here");
    view.update(|_, cx| {
        nav.go(
            Route {
                kind: RouteKind::Home,
                id: None,
                text: None,
            },
            cx,
        )
    });
    frame(view);
    assert!(!present(view, "now-playing-trim-row"));
    view.update(|_, cx| nav.back(cx));
    frame(view);
    edit(view);
    click(view, "trim-start-here");
    let mut next = playback(Trim::default());
    next.track.as_mut().expect("song").id = TrackId(8);
    engine.set_playback(next);
    frame(view);
    assert!(!present(view, "now-playing-trim-row"));
    assert!(engine.intents().is_empty());
}

#[gpui_kit::test]
fn existing_trim_is_dimmed_and_both_resets_save_the_whole_song(cx: &mut TestAppContext) {
    let (engine, _, view) = open(
        cx,
        playback(Trim {
            start_ms: 15_000,
            end_ms: Some(90_000),
        }),
    );
    assert!(present(view, "now-playing-trim"));
    assert!(!present(view, START));
    edit(view);
    let tree = nodes(view);
    assert!(
        tree.iter()
            .any(|node| node["label"] == "Start" && node["value"] == "0:15.0")
    );
    assert!(
        tree.iter()
            .any(|node| node["label"] == "End" && node["value"] == "1:30.0")
    );
    click(view, "trim-whole");
    assert!(!present(view, "trim-whole"));
    click(view, "trim-save");
    assert_eq!(engine.intents(), [saved(Trim::default())]);
    let menu = more(view);
    assert!(menu.iter().any(|item| item["label"] == "Play the whole song again"));
    choose(view, "down down down down down");
    assert_eq!(engine.intents(), [saved(Trim::default()), saved(Trim::default())]);
}

#[gpui_kit::test]
fn listen_waits_for_the_seek_then_pauses_between_seconds(cx: &mut TestAppContext) {
    let mut slice = playback(Trim::default());
    let (engine, _, view) = open(cx, slice.clone());
    edit(view);
    click(view, "trim-end-here");
    slice.status = PlayStatus::Playing;
    slice.position_ms = 60_000;
    engine.set_playback(slice.clone());
    frame(view);
    click(view, "trim-listen");
    assert_eq!(
        engine.intents(),
        [
            Intent::Playback(PlaybackIntent::SeekTo {
                ms: 39_350,
                play: 4,
                sequence: 1
            }),
            Intent::Playback(PlaybackIntent::Play),
        ]
    );
    slice.seek_sequence = 1;
    slice.position_ms = 42_000;
    engine.set_playback(slice);
    frame(view);
    assert_eq!(engine.intents().len(), 2);
    engine.set_mono_ms(350);
    view.executor().advance_clock(Duration::from_millis(350));
    frame(view);
    frame(view);
    assert_eq!(engine.intents().len(), 3);
    assert_eq!(engine.intents().last(), Some(&Intent::Playback(PlaybackIntent::Pause)));
}

#[gpui_kit::test]
fn listen_uses_the_new_start_and_a_bar_press_still_seeks(cx: &mut TestAppContext) {
    let (engine, _, view) = open(cx, playback(Trim::default()));
    edit(view);
    click(view, "trim-start-here");
    click(view, "trim-listen");
    assert_eq!(
        engine.intents(),
        [
            Intent::Playback(PlaybackIntent::SeekTo {
                ms: 42_350,
                play: 4,
                sequence: 1
            }),
            Intent::Playback(PlaybackIntent::Play),
        ]
    );
    let center = bounds_of(view, "now-playing-track").center();
    view.simulate_click(center, Modifiers::none());
    frame(view);
    assert!(matches!(
        engine.intents().last(),
        Some(Intent::Playback(PlaybackIntent::SeekTo { ms: 60_000, .. }))
    ));
}

#[gpui_kit::test]
fn listen_stays_inside_the_loaded_cut_and_cancel_drops_the_pause(cx: &mut TestAppContext) {
    let mut slice = playback(Trim {
        start_ms: 15_000,
        end_ms: Some(90_000),
    });
    let (engine, _, view) = open(cx, slice.clone());
    edit(view);
    click(view, "trim-whole");
    click(view, "trim-listen");
    assert_eq!(
        engine.intents(),
        [
            Intent::Playback(PlaybackIntent::SeekTo {
                ms: 87_000,
                play: 4,
                sequence: 1
            }),
            Intent::Playback(PlaybackIntent::Play),
        ]
    );
    slice.seek_sequence = 1;
    slice.status = PlayStatus::Playing;
    slice.position_ms = 87_000;
    engine.set_playback(slice);
    frame(view);
    click(view, "trim-cancel");
    engine.set_mono_ms(3_000);
    view.executor().advance_clock(Duration::from_secs(3));
    frame(view);
    assert_eq!(engine.intents().len(), 2);
}

#[gpui_kit::test]
fn only_songs_longer_than_five_seconds_offer_trim(cx: &mut TestAppContext) {
    let (engine, _, view) = open(cx, playback(Trim::default()));
    for duration_ms in [0, 5_000, 5_001] {
        let mut slice = playback(Trim::default());
        slice.duration_ms = duration_ms;
        slice.position_ms = 0;
        engine.set_playback(slice);
        frame(view);
        assert_eq!(
            more(view).iter().any(|item| item["label"] == "Trim song"),
            duration_ms > 5_000
        );
        view.simulate_keystrokes("escape");
        frame(view);
    }
}

//! Practice, the ambient mixer, trims and the speaker menu's timer.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::time::Duration;

use au_contracts::audio::{AmbientLayer, Span};
use au_contracts::engine::{
    Intent, LibraryIntent, LyricsSlice, PlayStatus, PlaybackIntent, PlaybackSlice, SleepMode, SleepState,
};
use au_contracts::ids::{ArtistId, TrackId};
use au_contracts::lyrics::{LyricLine, LyricsDoc, LyricsOrigin, LyricsState, SyncLevel, Voice};
use au_contracts::model::{ArtistRef, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::controls::{DropdownMenu as _, button};
use au_ui_kit::testing::{DESKTOP, shot, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme};
use au_ui_player::{ambient, lyrics::LyricsView, now_playing, practice};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, ElementId, IntoElement, Modifiers, MouseButton, Render, TestAppContext,
    VisualTestContext, Window, px, size,
};

// The shell and player are siblings. Exercise the real menu without a production dependency.
#[path = "../../au-ui-shell/src/player_bar/sleep.rs"]
mod sleep;

fn song() -> PlaybackSlice {
    PlaybackSlice {
        status: PlayStatus::Paused,
        play: 5,
        position_ms: 8_000,
        duration_ms: 180_000,
        track: Some(Track {
            id: TrackId(7),
            title: "Pencil skies".into(),
            artists: vec![ArtistRef {
                id: ArtistId(3),
                name: "Paper Weather".into(),
            }],
            album: None,
            disc_no: None,
            track_no: None,
            year: None,
            genres: vec![],
            duration_ms: 180_000,
            cover: None,
            versions: vec![],
            state: TrackState::default(),
            trim: Trim {
                start_ms: 4_000,
                end_ms: Some(170_000),
            },
            bpm: None,
            key: None,
        }),
        ..PlaybackSlice::default()
    }
}

fn lyrics(engine: &FakeEngine, sync: SyncLevel) {
    let lines = [
        "Fold the sky in four",
        "Put it by the door",
        "When the rain comes through",
        "Open it in blue",
    ]
    .into_iter()
    .zip(1u32..)
    .map(|(text, n)| LyricLine {
        start_ms: n * 4_000,
        end_ms: n * 4_000 + 3_500,
        text: text.into(),
        words: vec![],
        voice: Voice::Main,
        ruby: vec![],
        translation: None,
        romanized: None,
    })
    .collect();
    engine.set_lyrics(LyricsSlice {
        track: Some(TrackId(7)),
        state: LyricsState::Ready,
        doc: Some(Arc::new(LyricsDoc {
            origin: LyricsOrigin::User,
            sync,
            lang: Some("en".into()),
            lines,
            credits: vec![],
        })),
        ..LyricsSlice::default()
    });
}

struct Speaker(UiCx);

impl Render for Speaker {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let ui = self.0.clone();
        button("speaker", "Speaker").dropdown_menu(move |menu, _, cx| menu.item(sleep::item(ui.clone(), cx)))
    }
}

#[derive(Clone, Copy)]
enum Page {
    Ambient,
    Lyrics,
    Trim,
    Player,
    Speaker,
}

fn build(page: Page, engine: Arc<FakeEngine>, window: &mut Window, cx: &mut App) -> AnyView {
    let route = Route {
        kind: match page {
            Page::Ambient => RouteKind::Ambient,
            Page::Lyrics => RouteKind::Lyrics,
            _ => RouteKind::Player,
        },
        id: None,
        text: None,
    };
    let ui = UiCx {
        engine,
        nav: Nav::new(route.clone(), cx),
    };
    ui.share(cx);
    let mut registry = Registry::default();
    ambient::register(&mut registry);
    now_playing::register(&mut registry);
    sleep::register(&mut registry);
    registry.install(cx);
    match page {
        Page::Speaker => cx.new(|_| Speaker(ui)).into(),
        Page::Lyrics => {
            let view = LyricsView::new(ui, window, cx);
            view.update(cx, |view, cx| view.start_practice(cx));
            view.into()
        }
        Page::Trim => {
            let view = Registry::open(route, &ui, window, cx);
            window.defer(cx, move |window, cx| practice::open_trim(ui, window, cx));
            view
        }
        Page::Ambient | Page::Player => Registry::open(route, &ui, window, cx),
    }
}

fn frame(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
}

fn open(cx: &mut TestAppContext, page: Page, engine: Arc<FakeEngine>) -> &mut VisualTestContext {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = build(page, engine, window, cx);
        Root::new(view, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    cx.simulate_accessibility_activation();
    frame(cx);
    cx
}

fn click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    cx.update(|window, cx| window.click(id, cx));
    frame(cx);
}

fn shown(cx: &mut VisualTestContext) -> String {
    frame(cx);
    cx.update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility tree")
}

#[gpui_kit::test]
fn two_lines_make_a_loop(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(song());
    lyrics(&engine, SyncLevel::Line);
    let cx = open(cx, Page::Lyrics, engine.clone());
    click(cx, ("lyrics-line", 0usize));
    let at = cx.update(|window, _| window.find(("lyrics-line", 2usize)).bounds().center());
    let shift = Modifiers {
        shift: true,
        ..Modifiers::none()
    };
    cx.simulate_mouse_down(at, MouseButton::Left, shift);
    cx.simulate_mouse_up(at, MouseButton::Left, shift);
    frame(cx);
    let has_loop = |start_ms, end_ms| {
        engine.intents().contains(&Intent::Playback(PlaybackIntent::SetLoop {
            range: Some(Span { start_ms, end_ms }),
        }))
    };
    assert!(has_loop(4_000, 15_500));
    click(cx, "practice-start-plus");
    assert!(has_loop(4_010, 15_500));
    click(cx, "practice-end-minus");
    assert!(has_loop(4_010, 15_490));
    assert!(shown(cx).contains("0:15.49"));
    click(cx, "practice-stop");
    assert!(
        engine
            .intents()
            .contains(&Intent::Playback(PlaybackIntent::SetLoop { range: None }))
    );
}

#[gpui_kit::test]
fn speed_and_pitch_keys(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut play = song();
    play.dsp.speed = 1.25;
    play.dsp.pitch_semitones = 2.0;
    play.loop_range = Some(Span {
        start_ms: 3000,
        end_ms: 8000,
    });
    engine.set_playback(play.clone());
    lyrics(&engine, SyncLevel::None);
    let cx = open(cx, Page::Lyrics, engine.clone());
    for (key, expected) in [
        ("[", PlaybackIntent::SetSpeed { value: 1.20 }),
        ("]", PlaybackIntent::SetSpeed { value: 1.25 }),
        ("-", PlaybackIntent::SetPitch { semitones: 1.0 }),
        ("=", PlaybackIntent::SetPitch { semitones: 2.0 }),
    ] {
        cx.simulate_keystrokes(key);
        frame(cx);
        assert_eq!(engine.intents().last(), Some(&Intent::Playback(expected)));
    }
    cx.simulate_keystrokes("[ =");
    click(cx, "practice-start-here");
    let mut next = play.clone();
    next.position_ms = 11_000;
    engine.set_playback(next);
    frame(cx);
    click(cx, "practice-end-here");
    assert!(engine.intents().contains(&Intent::Playback(PlaybackIntent::SetLoop {
        range: Some(Span {
            start_ms: 8000,
            end_ms: 11000
        }),
    })));
    let before = engine.intents().len();
    click(cx, "practice-stop");
    let intents = engine.intents();
    for intent in [
        PlaybackIntent::SetLoop { range: play.loop_range },
        PlaybackIntent::SetSpeed { value: 1.25 },
        PlaybackIntent::SetPitch { semitones: 2.0 },
    ] {
        assert!(intents[before..].contains(&Intent::Playback(intent)));
    }
}

#[gpui_kit::test]
fn ambient_mix(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(PlaybackSlice {
        status: PlayStatus::Paused,
        ..PlaybackSlice::default()
    });
    let cx = open(cx, Page::Ambient, engine.clone());
    click(cx, ("ambient-switch", 0usize));
    click(cx, ("ambient-switch", 4usize));
    for (index, fraction) in [(0usize, 0.25), (4, 0.75)] {
        let bounds = cx.update(|window, _| window.find(("ambient-volume", index)).bounds());
        let mut at = bounds.center();
        at.x = bounds.origin.x + bounds.size.width * fraction;
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        frame(cx);
    }
    assert_eq!(engine.intents().len(), 3, "two switches and one leading volume change");
    cx.executor().advance_clock(Duration::from_millis(35));
    frame(cx);
    let intents = engine.intents();
    assert_eq!(intents.len(), 4, "one trailing change for the entire mix");
    let Some(Intent::Playback(PlaybackIntent::SetAmbient { layers })) = intents.last() else {
        panic!("expected a mix")
    };
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[0].sound, "rain");
    assert_eq!(layers[1].sound, "fire");
    assert!((layers[0].volume - 0.25).abs() < 0.04);
    assert!((layers[1].volume - 0.75).abs() < 0.04);
    assert!(
        intents
            .iter()
            .all(|i| matches!(i, Intent::Playback(PlaybackIntent::SetAmbient { .. })))
    );
    click(cx, "ambient-off");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Playback(PlaybackIntent::SetAmbient { layers: vec![] }))
    );
}

#[gpui_kit::test]
fn trim_preview(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(song());
    let cx = open(cx, Page::Player, engine.clone());
    click(cx, "now-playing-more");
    assert!(shown(cx).contains("Trim start and end"));
    cx.simulate_keystrokes("down down down down");
    frame(cx);
    cx.simulate_keystrokes("enter");
    frame(cx);
    for (id, expected) in [("trim-listen-start", 3_000), ("trim-listen-end", 169_000)] {
        let before = engine.intents().len();
        click(cx, id);
        let intents = engine.intents();
        assert!(intents[before..].iter().any(|i| matches!(i,
            Intent::Playback(PlaybackIntent::SeekTo { ms, play: 5, .. }) if *ms == expected)));
        assert!(intents[before..].contains(&Intent::Playback(PlaybackIntent::Play)));
        cx.executor().advance_clock(Duration::from_millis(1999));
        frame(cx);
        assert_eq!(engine.intents(), intents);
        cx.executor().advance_clock(Duration::from_millis(1));
        frame(cx);
        assert!(engine.intents()[intents.len()..].contains(&Intent::Playback(PlaybackIntent::Pause)));
    }
    click(cx, "trim-now-start");
    click(cx, "trim-save");
    assert!(engine.intents().contains(&Intent::Library(LibraryIntent::SetTrim {
        track: TrackId(7),
        trim: Trim {
            start_ms: 8_000,
            end_ms: Some(170_000)
        },
    })));
}

#[gpui_kit::test]
fn cancel_trims(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(song());
    let cx = open(cx, Page::Trim, engine.clone());
    click(cx, "trim-remove");
    cx.simulate_keystrokes("escape");
    frame(cx);
    assert!(!shown(cx).contains("Remove trims"));
    assert!(engine.intents().is_empty());
}

#[gpui_kit::test]
fn sleep_timer_shows_time_left(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(PlaybackSlice {
        sleep: Some(SleepState {
            mode: SleepMode::After { minutes: 15 },
            ends_at_mono_ms: Some(900_000),
        }),
        ..PlaybackSlice::default()
    });
    engine.set_mono_ms(61_000);
    let cx = open(cx, Page::Speaker, engine.clone());
    click(cx, "speaker");
    assert!(shown(cx).contains("13:59"));
    engine.set_mono_ms(62_000);
    cx.executor().advance_clock(Duration::from_secs(1));
    assert!(shown(cx).contains("13:58"));
    cx.simulate_keystrokes("down enter");
    frame(cx);
    click(cx, ("sleep-mode", 1usize));
    assert_eq!(
        engine.intents(),
        vec![Intent::Playback(PlaybackIntent::Sleep {
            mode: SleepMode::After { minutes: 30 }
        })]
    );
}

#[test]
fn practice_pictures() {
    std::fs::create_dir_all(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/shots/practice")).expect("picture folder");
    for (name, page, dimensions, mode) in [
        ("ambient-dark", Page::Ambient, DESKTOP, ThemeMode::Dark),
        ("ambient-light", Page::Ambient, DESKTOP, ThemeMode::Light),
        (
            "ambient-phone",
            Page::Ambient,
            size(px(360.0), px(640.0)),
            ThemeMode::Dark,
        ),
        ("lyrics", Page::Lyrics, DESKTOP, ThemeMode::Dark),
        ("trim", Page::Trim, DESKTOP, ThemeMode::Light),
    ] {
        shot(&format!("practice/{name}"), dimensions, mode, move |window, cx| {
            let engine = FakeEngine::new();
            let mut play = song();
            play.ambient = vec![
                AmbientLayer {
                    sound: "rain".into(),
                    volume: 0.64,
                },
                AmbientLayer {
                    sound: "vinyl".into(),
                    volume: 0.28,
                },
                AmbientLayer {
                    sound: "wind".into(),
                    volume: 0.40,
                },
            ];
            if matches!(page, Page::Lyrics) {
                play.loop_range = Some(Span {
                    start_ms: 8000,
                    end_ms: 15_500,
                });
                play.dsp.speed = 0.85;
                lyrics(&engine, SyncLevel::Line);
            }
            engine.set_playback(play);
            build(page, engine, window, cx)
        });
    }
}

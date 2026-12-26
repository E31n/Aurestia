//! Practising on the lyrics, and the page with ambient sounds.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::audio::{AmbientLayer, Span};
use au_contracts::engine::{Intent, LibraryIntent, LyricsSlice, PlayStatus, PlaybackIntent, PlaybackSlice};
use au_contracts::ids::TrackId;
use au_contracts::lyrics::{LyricLine, LyricsDoc, LyricsOrigin, LyricsState, SyncLevel, Voice};
use au_contracts::model::{Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, shot, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyView, App, ElementId, Modifiers, TestAppContext, VisualTestContext, Window};

fn build(kind: RouteKind, engine: Arc<FakeEngine>, window: &mut Window, cx: &mut App) -> AnyView {
    let route = Route {
        kind,
        id: None,
        text: None,
    };
    let ui = UiCx {
        engine,
        nav: Nav::new(route.clone(), cx),
    };
    ui.share(cx);
    let mut registry = Registry::default();
    au_ui_player::register(&mut registry);
    registry.install(cx);
    Registry::open(route, &ui, window, cx)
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

fn open(cx: &mut TestAppContext, kind: RouteKind, engine: Arc<FakeEngine>) -> &mut VisualTestContext {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = build(kind, engine, window, cx);
        Root::new(view, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    frame(cx);
    cx
}

fn there(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    cx.update(|window, _| window.try_find(id)).is_some()
}

fn press(cx: &mut VisualTestContext, id: impl Into<ElementId>, shift: bool) {
    let modifiers = Modifiers {
        shift,
        ..Modifiers::default()
    };
    cx.update(|window, cx| window.click_with_modifiers(id, modifiers, cx));
    frame(cx);
}

fn song(trim: Trim) -> Track {
    Track {
        id: TrackId(19),
        title: "Paper Lanterns".into(),
        artists: Vec::new(),
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 60_000,
        cover: None,
        versions: Vec::new(),
        state: TrackState::default(),
        trim,
        bpm: None,
        key: None,
    }
}

fn playing(loop_range: Option<Span>) -> PlaybackSlice {
    PlaybackSlice {
        status: PlayStatus::Paused,
        play: 3,
        track: Some(song(Trim::default())),
        position_ms: 9_200,
        duration_ms: 60_000,
        loop_range,
        ..PlaybackSlice::default()
    }
}

fn words(offset_ms: i32) -> LyricsSlice {
    let line = |start_ms, end_ms, text: &str| LyricLine {
        start_ms,
        end_ms,
        text: text.into(),
        words: Vec::new(),
        voice: Voice::Main,
        ruby: Vec::new(),
        romanized: None,
        translation: None,
    };
    LyricsSlice {
        track: Some(TrackId(19)),
        state: LyricsState::Ready,
        doc: Some(Arc::new(LyricsDoc {
            origin: LyricsOrigin::Lrclib,
            sync: SyncLevel::Line,
            lang: None,
            lines: vec![
                line(5_000, 8_000, "Lanterns glow along the quiet"),
                line(9_000, 12_000, "Footsteps fade beside the harbor"),
                line(13_000, 17_000, "Silver waves begin to hum"),
            ],
            credits: Vec::new(),
        })),
        offset_ms,
        ..LyricsSlice::default()
    }
}

fn last(engine: &FakeEngine) -> Option<Intent> {
    engine.intents().last().cloned()
}

fn repeat(start_ms: u32, end_ms: u32) -> Option<Intent> {
    let range = Some(Span { start_ms, end_ms });
    Some(Intent::Playback(PlaybackIntent::SetLoop { range }))
}

#[gpui_kit::test]
fn two_lines_make_a_loop(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playing(None));
    engine.set_lyrics(words(200));
    let cx = open(cx, RouteKind::Lyrics, engine.clone());
    press(cx, ("lyrics-line", 1_usize), false);
    assert!(
        matches!(
            last(&engine),
            Some(Intent::Playback(PlaybackIntent::SeekTo { ms: 8_800, .. }))
        ),
        "a press seeks to the line at the chosen offset"
    );

    press(cx, "lyrics-practice", false);
    assert!(there(cx, "practice-bar"));
    press(cx, ("lyrics-line", 1_usize), false);
    // A short lead-in, and 200 ms earlier as the user moved the lyrics.
    assert_eq!(last(&engine), repeat(8_650, 11_800));
    press(cx, ("lyrics-line", 2_usize), true);
    assert_eq!(last(&engine), repeat(8_650, 16_800));
    press(cx, ("lyrics-line", 0_usize), true);
    assert_eq!(
        last(&engine),
        repeat(4_650, 11_800),
        "also backwards, from the first press"
    );

    // Fine-tuning by a hundredth and a tenth of a second.
    press(cx, "practice-to", false);
    engine.set_playback(playing(Some(Span {
        start_ms: 8_650,
        end_ms: 11_800,
    })));
    frame(cx);
    cx.simulate_keystrokes("right");
    assert_eq!(last(&engine), repeat(8_650, 11_810));
    cx.simulate_keystrokes("shift-left");
    assert_eq!(last(&engine), repeat(8_650, 11_700));

    press(cx, "lyrics-practice", false);
    assert!(!there(cx, "practice-bar"));
    assert_eq!(
        last(&engine),
        Some(Intent::Playback(PlaybackIntent::SetLoop { range: None })),
        "nothing repeats without its bar"
    );
}

#[gpui_kit::test]
fn a_part_without_lyrics(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playing(None));
    let cx = open(cx, RouteKind::Lyrics, engine.clone());
    press(cx, "lyrics-practice", false);
    press(cx, "practice-from", false);
    assert!(engine.intents().is_empty(), "a start alone does nothing yet");
    engine.set_playback(PlaybackSlice {
        position_ms: 20_000,
        ..playing(None)
    });
    frame(cx);
    press(cx, "practice-to", false);
    assert_eq!(last(&engine), repeat(9_200, 20_000));
    engine.set_playback(playing(Some(Span {
        start_ms: 9_200,
        end_ms: 20_000,
    })));
    frame(cx);
    press(cx, "practice-clear", false);
    assert_eq!(
        last(&engine),
        Some(Intent::Playback(PlaybackIntent::SetLoop { range: None }))
    );
}

#[gpui_kit::test]
fn speed_and_pitch_keys(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playing(None));
    let cx = open(cx, RouteKind::Lyrics, engine.clone());
    cx.simulate_keystrokes("[");
    assert!(engine.intents().is_empty(), "only while somebody practises");
    press(cx, "lyrics-practice", false);
    cx.simulate_keystrokes("[ ] - =");
    let sent = engine.intents();
    let speeds: Vec<_> = sent
        .iter()
        .filter_map(|intent| match intent {
            Intent::Playback(PlaybackIntent::SetSpeed { value }) => Some((value * 100.0).round()),
            Intent::Playback(PlaybackIntent::SetPitch { semitones }) => Some(*semitones),
            _ => None,
        })
        .collect();
    assert_eq!(speeds, [95.0, 105.0, -1.0, 1.0]);
}

#[gpui_kit::test]
fn a_part_can_be_all_that_is_played(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let part = Span {
        start_ms: 5_000,
        end_ms: 15_000,
    };
    let mut slice = playing(Some(part));
    engine.set_playback(slice.clone());
    let cx = open(cx, RouteKind::Lyrics, engine.clone());
    assert!(
        there(cx, "practice-bar"),
        "what repeats has its bar when somebody comes back"
    );
    press(cx, "practice-more", false);
    cx.simulate_keystrokes("down enter");
    frame(cx);
    let trim = Trim {
        start_ms: 5_000,
        end_ms: Some(15_000),
    };
    let set = |trim| {
        Some(Intent::Library(LibraryIntent::SetTrim {
            track: TrackId(19),
            trim,
        }))
    };
    assert_eq!(last(&engine), set(trim));

    slice.loop_range = None;
    slice.track = Some(song(trim));
    engine.set_playback(slice);
    frame(cx);
    press(cx, "practice-more", false);
    cx.simulate_keystrokes("down enter");
    frame(cx);
    assert_eq!(last(&engine), set(Trim::default()));
}

fn layers(of: &[(&str, f32)]) -> Vec<AmbientLayer> {
    of.iter()
        .map(|(sound, volume)| AmbientLayer {
            sound: (*sound).to_owned(),
            volume: *volume,
        })
        .collect()
}

#[gpui_kit::test]
fn ambient_mix(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let cx = open(cx, RouteKind::Ambient, engine.clone());
    assert!(!there(cx, "ambient-off"));
    let set = |of: &[(&str, f32)]| Some(Intent::Playback(PlaybackIntent::SetAmbient { layers: layers(of) }));
    press(cx, "ambient-rain", false);
    assert_eq!(last(&engine), set(&[("rain", 0.5)]));

    let mix = [("rain", 0.3), ("vinyl", 0.8)];
    engine.set_playback(PlaybackSlice {
        ambient: layers(&mix),
        ..PlaybackSlice::default()
    });
    frame(cx);
    press(cx, "ambient-fire", false);
    assert_eq!(last(&engine), set(&[("rain", 0.3), ("vinyl", 0.8), ("fire", 0.5)]));
    press(cx, "ambient-rain", false);
    assert_eq!(last(&engine), set(&[("vinyl", 0.8)]), "each one on its own");
    press(cx, "ambient-off", false);
    assert_eq!(last(&engine), set(&[]));
}

#[test]
fn pictures() {
    shot("practice/ambient", DESKTOP, ThemeMode::Dark, |window, cx| {
        let engine = FakeEngine::new();
        engine.set_playback(PlaybackSlice {
            ambient: layers(&[("rain", 0.6), ("fire", 0.35)]),
            ..PlaybackSlice::default()
        });
        build(RouteKind::Ambient, engine, window, cx)
    });
    shot("practice/bar", DESKTOP, ThemeMode::Dark, |window, cx| {
        let engine = FakeEngine::new();
        let mut slice = playing(Some(Span {
            start_ms: 8_850,
            end_ms: 17_000,
        }));
        slice.dsp.speed = 0.85;
        slice.dsp.pitch_semitones = -2.0;
        engine.set_playback(slice);
        engine.set_lyrics(words(0));
        build(RouteKind::Lyrics, engine, window, cx)
    });
}

//! The Lyrics view: timing, seeking, manual scroll pause, layers, voices, resize, states, reduced motion and shots.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{
    CoverData, Intent, LyricsIntent, LyricsSlice, PlayStatus, PlaybackIntent, PlaybackSlice, Query, QueryResult,
    SettingKey, SettingsIntent, SettingsSlice, ThemeSlice,
};
use au_contracts::home::Accent;
use au_contracts::ids::{ArtistId, CoverId, SourceId, TrackId, VersionId};
use au_contracts::lyrics::{
    Cursor, LyricLayers, LyricLine, LyricWord, LyricsChoice, LyricsDoc, LyricsOrigin, LyricsState, Ruby, SyncLevel,
    Voice,
};
use au_contracts::model::{
    ArtistRef, AudioFormat, Availability, Codec, ReplayGain, Track, TrackState, TrackVersion, Trim,
};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_lyrics::timing::Timing;
use au_testkit::FakeEngine;
use au_ui_kit::backdrop;
use au_ui_kit::testing::{DESKTOP, shot, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme};
use au_ui_player::lyrics::metrics::{
    AvailableLayers, BlurTier, active_anchor_y, active_choice_key, blur_tier, font_sizes, format_offset_s,
    frame_wait_ms, line_opacity, scaled_font_sizes, voice_font_size,
};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyView, App, Bounds, ElementId, Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent, Size, TestAppContext,
    VisualTestContext, Window, point, px,
};
use serde_json::Value;

const TRACK_ID: TrackId = TrackId(19);
const COVER_ID: CoverId = CoverId(55);

fn route(kind: RouteKind) -> Route {
    Route {
        kind,
        id: None,
        text: None,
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

fn track(title: &str, artist: &str) -> Track {
    Track {
        id: TRACK_ID,
        title: title.to_owned(),
        artists: vec![ArtistRef {
            id: ArtistId(1),
            name: artist.to_owned(),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 180_000,
        cover: Some(COVER_ID),
        versions: vec![TrackVersion {
            id: VersionId(1),
            source: SourceId(1),
            item: "lantern-walk/01.flac".into(),
            title: title.to_owned(),
            album: None,
            format: AudioFormat {
                codec: Codec::Flac,
                sample_rate_hz: Some(44_100),
                bit_depth: Some(16),
                channels: Some(2),
                bitrate_kbps: Some(900),
            },
            size_bytes: Some(24_000_000),
            availability: Availability::Local,
            gain: ReplayGain::default(),
        }],
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn cover_image() -> image::RgbaImage {
    const SIDE: u32 = 256;
    let mut img = image::RgbaImage::new(SIDE, SIDE);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let colour = if x + y < SIDE {
                [46, 86, 138, 255]
            } else {
                [188, 128, 72, 255]
            };
            img.put_pixel(x, y, image::Rgba(colour));
        }
    }
    img
}

fn prepare_cover(engine: &FakeEngine) {
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(cover_image())
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("cover png encodes");
    for side in [64_u32, 128, 256, 512, 1024] {
        engine.answer(
            Query::Cover { id: COVER_ID, px: side },
            QueryResult::Cover(CoverData::Bytes(bytes.clone())),
        );
    }
}

fn playback(status: PlayStatus, position_ms: u32) -> PlaybackSlice {
    PlaybackSlice {
        status,
        play: 3,
        track: Some(track("Paper Lanterns", "Harbor Trio")),
        version: Some(VersionId(1)),
        position_ms,
        at_mono_ms: 0,
        duration_ms: 180_000,
        ..PlaybackSlice::default()
    }
}

fn line(start_ms: u32, end_ms: u32, text: &str, voice: Voice) -> LyricLine {
    LyricLine {
        start_ms,
        end_ms,
        text: text.to_owned(),
        words: Vec::new(),
        voice,
        ruby: Vec::new(),
        romanized: None,
        translation: None,
    }
}

fn word_line(start_ms: u32, end_ms: u32, parts: &[(&str, u32, u32)], voice: Voice) -> LyricLine {
    let mut text = String::new();
    let mut words = Vec::with_capacity(parts.len());
    for (idx, (word, w_start, w_end)) in parts.iter().enumerate() {
        if idx > 0 {
            text.push(' ');
        }
        let from = text.len() as u32;
        text.push_str(word);
        let to = text.len() as u32;
        words.push(LyricWord {
            start_ms: *w_start,
            end_ms: *w_end,
            from,
            to,
        });
    }
    LyricLine {
        start_ms,
        end_ms,
        text,
        words,
        voice,
        ruby: Vec::new(),
        romanized: None,
        translation: None,
    }
}

/// Invented word-synced English fixture used for timing, seeking, scrolling and screenshot tests.
fn invented_word_doc() -> Arc<LyricsDoc> {
    Arc::new(LyricsDoc {
        origin: LyricsOrigin::Lrclib,
        sync: SyncLevel::Word,
        lang: Some("en".into()),
        lines: vec![
            word_line(
                1_000,
                4_500,
                &[
                    ("Lanterns", 1_000, 1_800),
                    ("glow", 1_800, 2_500),
                    ("along", 2_500, 3_300),
                    ("the", 3_300, 3_600),
                    ("quiet", 3_600, 4_500),
                ],
                Voice::Main,
            ),
            word_line(
                5_000,
                8_600,
                &[
                    ("Footsteps", 5_000, 5_900),
                    ("fade", 5_900, 6_600),
                    ("beside", 6_600, 7_400),
                    ("the", 7_400, 7_700),
                    ("harbor", 7_700, 8_600),
                ],
                Voice::Main,
            ),
            word_line(
                9_000,
                12_800,
                &[
                    ("Silver", 9_000, 9_800),
                    ("waves", 9_800, 10_600),
                    ("begin", 10_600, 11_400),
                    ("to", 11_400, 11_700),
                    ("hum", 11_700, 12_800),
                ],
                Voice::Second,
            ),
            word_line(
                13_200,
                15_800,
                &[("soft", 13_200, 14_000), ("echo", 14_000, 15_800)],
                Voice::Background,
            ),
            word_line(
                16_500,
                20_500,
                &[
                    ("Morning", 16_500, 17_400),
                    ("clouds", 17_400, 18_300),
                    ("drift", 18_300, 19_200),
                    ("past", 19_200, 19_800),
                    ("us", 19_800, 20_500),
                ],
                Voice::Main,
            ),
            word_line(
                21_000,
                25_000,
                &[
                    ("Folding", 21_000, 22_000),
                    ("maps", 22_000, 22_800),
                    ("we", 22_800, 23_200),
                    ("never", 23_200, 24_000),
                    ("kept", 24_000, 25_000),
                ],
                Voice::Main,
            ),
            word_line(
                26_000,
                30_000,
                &[
                    ("Windows", 26_000, 27_000),
                    ("hold", 27_000, 27_800),
                    ("the", 27_800, 28_100),
                    ("amber", 28_100, 29_000),
                    ("sky", 29_000, 30_000),
                ],
                Voice::Main,
            ),
            word_line(
                31_000,
                35_000,
                &[
                    ("Tea", 31_000, 31_700),
                    ("grows", 31_700, 32_500),
                    ("cool", 32_500, 33_300),
                    ("on", 33_300, 33_700),
                    ("cedar", 33_700, 34_400),
                    ("wood", 34_400, 35_000),
                ],
                Voice::Main,
            ),
            word_line(
                36_000,
                40_000,
                &[
                    ("Far", 36_000, 36_800),
                    ("bells", 36_800, 37_700),
                    ("count", 37_700, 38_500),
                    ("the", 38_500, 38_800),
                    ("turning", 38_800, 39_400),
                    ("tide", 39_400, 40_000),
                ],
                Voice::Main,
            ),
            word_line(
                41_000,
                45_000,
                &[
                    ("We", 41_000, 41_600),
                    ("wait", 41_600, 42_500),
                    ("until", 42_500, 43_400),
                    ("the", 43_400, 43_800),
                    ("breeze", 43_800, 45_000),
                ],
                Voice::Main,
            ),
            word_line(
                46_000,
                50_000,
                &[
                    ("carries", 46_000, 47_200),
                    ("every", 47_200, 48_300),
                    ("note", 48_300, 49_100),
                    ("away", 49_100, 50_000),
                ],
                Voice::Main,
            ),
            word_line(
                51_000,
                55_000,
                &[
                    ("quietly", 51_000, 52_500),
                    ("into", 52_500, 53_600),
                    ("dawn", 53_600, 55_000),
                ],
                Voice::Background,
            ),
        ],
        credits: vec!["Words written for testing only".into()],
    })
}

/// Invented Japanese lyrics with furigana, romanisation and translation layers.
fn invented_japanese_doc() -> Arc<LyricsDoc> {
    let text1 = "夜空に光る小さな灯り";
    let ruby1 = vec![
        Ruby {
            from: 0,
            to: "夜空".len() as u32,
            reading: "よぞら".into(),
        },
        Ruby {
            from: "夜空に".len() as u32,
            to: "夜空に光".len() as u32,
            reading: "ひか".into(),
        },
        Ruby {
            from: "夜空に光る".len() as u32,
            to: "夜空に光る小".len() as u32,
            reading: "ちい".into(),
        },
        Ruby {
            from: "夜空に光る小さな".len() as u32,
            to: "夜空に光る小さな灯".len() as u32,
            reading: "あか".into(),
        },
    ];
    let text2 = "静かな風と歩く坂道";
    let ruby2 = vec![
        Ruby {
            from: 0,
            to: "静".len() as u32,
            reading: "しず".into(),
        },
        Ruby {
            from: "静かな".len() as u32,
            to: "静かな風".len() as u32,
            reading: "かぜ".into(),
        },
        Ruby {
            from: "静かな風と".len() as u32,
            to: "静かな風と歩".len() as u32,
            reading: "ある".into(),
        },
        Ruby {
            from: "静かな風と歩く".len() as u32,
            to: text2.len() as u32,
            reading: "さかみち".into(),
        },
    ];
    let text3 = "朝が来るまで語り合おう";
    let ruby3 = vec![
        Ruby {
            from: 0,
            to: "朝".len() as u32,
            reading: "あさ".into(),
        },
        Ruby {
            from: "朝が".len() as u32,
            to: "朝が来".len() as u32,
            reading: "く".into(),
        },
    ];

    Arc::new(LyricsDoc {
        origin: LyricsOrigin::Embedded,
        sync: SyncLevel::Line,
        lang: Some("ja".into()),
        lines: vec![
            LyricLine {
                start_ms: 0,
                end_ms: 4_000,
                text: text1.into(),
                words: Vec::new(),
                voice: Voice::Main,
                ruby: ruby1,
                romanized: Some("Yozora ni hikaru chiisana akari".into()),
                translation: Some("A small light glowing in the night sky".into()),
            },
            LyricLine {
                start_ms: 4_000,
                end_ms: 8_000,
                text: text2.into(),
                words: Vec::new(),
                voice: Voice::Main,
                ruby: ruby2,
                romanized: Some("Shizukana kaze to aruku sakamichi".into()),
                translation: Some("Walking up the hill with a quiet breeze".into()),
            },
            LyricLine {
                start_ms: 8_000,
                end_ms: 12_000,
                text: text3.into(),
                words: Vec::new(),
                voice: Voice::Second,
                ruby: ruby3,
                romanized: Some("Asa ga kuru made katariaou".into()),
                translation: Some("Let us keep talking until morning arrives".into()),
            },
        ],
        credits: vec!["Sample text invented for testing".into()],
    })
}

fn invented_long_english_doc() -> Arc<LyricsDoc> {
    Arc::new(LyricsDoc {
        origin: LyricsOrigin::Sidecar,
        sync: SyncLevel::Line,
        lang: Some("en".into()),
        lines: vec![
            line(
                0,
                5_000,
                "We crossed the wooden bridge before the first blue train arrived beside the market square",
                Voice::Main,
            ),
            line(
                5_000,
                10_000,
                "Every folded timetable in my coat pocket remembered another coastal station and another rainy afternoon",
                Voice::Main,
            ),
            line(
                10_000,
                15_000,
                "Wait by the harbor lantern until the evening ferry turns toward the quiet northern pier",
                Voice::Second,
            ),
            line(
                15_000,
                20_000,
                "Soft bells echo through the open arcade while the streetlights flicker on one by one",
                Voice::Background,
            ),
        ],
        credits: Vec::new(),
    })
}

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>, reduce_motion: bool) -> (UiCx, &mut VisualTestContext) {
    cx.update(|cx| {
        if !cx.has_global::<Registry>() {
            au_ui_kit::init(cx);
        }
        let base = theme(ThemeMode::Dark);
        set_theme(
            &ThemeSlice {
                reduce_motion,
                backdrop: Some(COVER_ID),
                accent: Accent::Auto,
                ..base
            },
            cx,
        );
    });
    let mut reg = Registry::default();
    au_ui_player::lyrics::register(&mut reg);
    cx.update(|cx| reg.install(cx));
    let ui = cx.update(|cx| {
        let ui = UiCx {
            engine,
            nav: Nav::new(route(RouteKind::Lyrics), cx),
        };
        ui.share(cx);
        ui
    });
    let page_ui = ui.clone();
    let (_, view) = cx.add_window_view(|window, cx| {
        let page = Registry::open(route(RouteKind::Lyrics), &page_ui, window, cx);
        Root::new(page, window, cx)
    });
    view.simulate_resize(DESKTOP);
    frame(view);
    frame(view);
    (ui, view)
}

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn bounds_of(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Bounds<Pixels> {
    cx.update(|window, _| window.find(id).bounds())
}

fn tree(cx: &mut VisualTestContext) -> Value {
    cx.simulate_accessibility_activation();
    frame(cx);
    let json = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility gives a tree");
    serde_json::from_str(&json).expect("tree is JSON")
}

fn tree_nodes(cx: &mut VisualTestContext) -> Vec<Value> {
    tree(cx)["nodes"]
        .as_object()
        .expect("has nodes")
        .values()
        .cloned()
        .collect()
}

fn has_label(nodes: &[Value], expected: &str) -> bool {
    nodes
        .iter()
        .any(|node| node["aria"]["role"].as_str() == Some("Label") && node["aria"]["value"].as_str() == Some(expected))
}

fn has_menu_item(nodes: &[Value], label: &str) -> bool {
    nodes
        .iter()
        .any(|node| node["aria"]["role"].as_str() == Some("MenuItem") && node["aria"]["label"].as_str() == Some(label))
}

#[test]
fn active_line_and_word_match_timing() {
    let doc = invented_word_doc();
    let timing = Timing::new(doc.clone(), 0);
    // 40 checked moments across intros, word middles, word boundaries, gaps and line ends.
    let checks: [(u32, Option<u32>, Option<u32>, f32); 40] = [
        (0, None, None, 0.0),
        (500, None, None, 0.0),
        (999, None, None, 0.0),
        (1_000, Some(0), Some(0), 0.0),
        (1_200, Some(0), Some(0), 0.25),
        (1_400, Some(0), Some(0), 0.5),
        (1_600, Some(0), Some(0), 0.75),
        (1_799, Some(0), Some(0), 799.0 / 800.0),
        (1_800, Some(0), Some(1), 0.0),
        (2_150, Some(0), Some(1), 0.5),
        (2_500, Some(0), Some(2), 0.0),
        (2_900, Some(0), Some(2), 0.5),
        (3_300, Some(0), Some(3), 0.0),
        (3_450, Some(0), Some(3), 0.5),
        (3_600, Some(0), Some(4), 0.0),
        (4_050, Some(0), Some(4), 0.5),
        (4_500, Some(0), Some(4), 1.0),
        (4_999, Some(0), Some(4), 1.0),
        (5_000, Some(1), Some(0), 0.0),
        (5_450, Some(1), Some(0), 0.5),
        (5_900, Some(1), Some(1), 0.0),
        (6_250, Some(1), Some(1), 0.5),
        (6_600, Some(1), Some(2), 0.0),
        (7_000, Some(1), Some(2), 0.5),
        (7_400, Some(1), Some(3), 0.0),
        (7_700, Some(1), Some(4), 0.0),
        (8_150, Some(1), Some(4), 0.5),
        (8_800, Some(1), Some(4), 1.0),
        (9_000, Some(2), Some(0), 0.0),
        (9_400, Some(2), Some(0), 0.5),
        (9_800, Some(2), Some(1), 0.0),
        (10_200, Some(2), Some(1), 0.5),
        (10_600, Some(2), Some(2), 0.0),
        (11_400, Some(2), Some(3), 0.0),
        (11_700, Some(2), Some(4), 0.0),
        (12_250, Some(2), Some(4), 0.5),
        (13_200, Some(3), Some(0), 0.0),
        (13_600, Some(3), Some(0), 0.5),
        (14_900, Some(3), Some(1), 0.5),
        (55_500, Some(11), Some(2), 1.0),
    ];

    for (idx, (ms, expected_line, expected_word, expected_progress)) in checks.into_iter().enumerate() {
        let got = timing.at(ms);
        assert_eq!(got.line, expected_line, "check {idx} line at {ms} ms");
        assert_eq!(got.word, expected_word, "check {idx} word at {ms} ms");
        assert!(
            (got.word_progress - expected_progress).abs() < 0.01,
            "check {idx} progress at {ms} ms: got {}, expected {expected_progress}",
            got.word_progress
        );
    }

    // Offset shifts lyrics earlier when positive.
    let shifted = Timing::new(doc.clone(), 500);
    assert_eq!(shifted.at(4_500).line, Some(1));
    assert_eq!(format_offset_s(0), "0.0 s");
    assert_eq!(format_offset_s(100), "+0.1 s");
    assert_eq!(format_offset_s(-200), "\u{2212}0.2 s");

    // Word sync wakes frequently inside a word, line sync sleeps until next line.
    let mid_word = Cursor {
        line: Some(0),
        word: Some(0),
        word_progress: 0.5,
    };
    let word_wait = frame_wait_ms(&doc, &timing, 1_400, 0, mid_word, 1.0).expect("word sync waits");
    assert!(word_wait <= 16, "word sync ticks at display rate, got {word_wait} ms");

    let line_doc = invented_japanese_doc();
    let line_timing = Timing::new(line_doc.clone(), 0);
    let line_wait = frame_wait_ms(&line_doc, &line_timing, 1_000, 0, Cursor::default(), 1.0).expect("line sync waits");
    assert_eq!(line_wait, 3_000);
}

#[gpui_kit::test]
fn click_seeks_to_line(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Paused, 1_200));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(invented_word_doc()),
        ..LyricsSlice::default()
    });
    prepare_cover(&engine);
    let (_, view) = open(cx, engine.clone(), true);

    view.update(|window, cx| window.click(("lyrics-line", 2usize), cx));
    frame(view);

    let last = engine.intents().last().cloned().expect("clicking a line seeks");
    let Intent::Playback(PlaybackIntent::SeekTo { ms, play, sequence }) = last else {
        panic!("expected SeekTo, got {last:?}");
    };
    assert_eq!(ms, 9_000);
    assert_eq!(play, 3);
    assert!(sequence >= 1);

    let original = invented_word_doc();
    let mut doc = original.clone();
    au_lyrics::timing::retime(Arc::make_mut(&mut doc), &original, 25);
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(doc),
        offset_ms: 150,
        drift_percent: 25,
        ..LyricsSlice::default()
    });
    frame(view);
    view.update(|window, cx| window.click(("lyrics-line", 2usize), cx));
    frame(view);
    assert!(matches!(
        engine.intents().last(),
        Some(Intent::Playback(PlaybackIntent::SeekTo { ms: 7_050, .. }))
    ));
}

#[gpui_kit::test]
fn manual_scroll_pauses_following(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Playing, 1_200));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(invented_word_doc()),
        ..LyricsSlice::default()
    });
    prepare_cover(&engine);
    let (_, view) = open(cx, engine.clone(), true);
    assert!(!present(view, "lyrics-back-to-now"));

    let center = bounds_of(view, "lyrics-scroll").center();
    view.simulate_event(ScrollEvent {
        position: center,
        delta: ScrollDelta::Lines(point(0.0, -3.0)),
        ..ScrollEvent::default()
    });
    frame(view);
    assert!(
        present(view, "lyrics-back-to-now"),
        "Back to now appears right after manual scroll"
    );

    // Still paused after 3 s.
    view.executor().advance_clock(Duration::from_secs(3));
    frame(view);
    assert!(
        present(view, "lyrics-back-to-now"),
        "manual scroll stays paused before 4 s"
    );

    // Resumes automatically after 4 s total.
    view.executor().advance_clock(Duration::from_secs(2));
    frame(view);
    assert!(
        !present(view, "lyrics-back-to-now"),
        "following resumes after the 4 s pause"
    );

    // Clicking Back to now also resumes immediately.
    view.simulate_event(ScrollEvent {
        position: center,
        delta: ScrollDelta::Lines(point(0.0, -2.0)),
        ..ScrollEvent::default()
    });
    frame(view);
    assert!(present(view, "lyrics-back-to-now"));
    let before = engine.intents();
    let at = bounds_of(view, "lyrics-back-to-now").center();
    view.simulate_click(at, gpui_kit::Modifiers::none());
    frame(view);
    assert!(!present(view, "lyrics-back-to-now"));
    assert_eq!(
        engine.intents(),
        before,
        "the click must not seek to the line underneath"
    );
}

#[gpui_kit::test]
fn dictionary_prompt_tracks_the_layer_and_replacement_document(cx: &mut TestAppContext) {
    use au_ui_kit::sung_line::JapaneseDictionaryPrompt;
    use gpui_kit::{InteractiveElement as _, IntoElement as _, TestSupportExt as _, div};

    cx.update(|cx| {
        cx.set_global(JapaneseDictionaryPrompt(|_| {
            Some(div().id("dictionary-prompt").test_support().into_any_element())
        }));
    });
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Paused, 1_000));
    let raw = au_lyrics::lrc::parse_lrc("[00:01]木の駅");
    let mut slice = LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(Arc::new(raw.clone())),
        ..LyricsSlice::default()
    };
    engine.set_lyrics(slice.clone());
    prepare_cover(&engine);
    let (_, view) = open(cx, engine.clone(), true);
    assert!(!present(view, "dictionary-prompt"));
    slice.layers.romanized = true;
    engine.set_lyrics(slice.clone());
    frame(view);
    assert!(present(view, "dictionary-prompt"));
    view.update(|window, cx| window.click("lyrics-menu", cx));
    frame(view);
    let nodes = tree_nodes(view);
    assert!(has_menu_item(&nodes, "Romanization · Choose Japanese dictionary…"));
    assert!(!has_menu_item(&nodes, "Romanization"));
    view.simulate_keystrokes("escape");
    frame(view);
    let mut annotated = raw.clone();
    annotated.lines[0].romanized = Some("ki no eki".into());
    slice.doc = Some(Arc::new(annotated));
    engine.set_lyrics(slice.clone());
    frame(view);
    assert!(!present(view, "dictionary-prompt"));
    slice.doc = Some(Arc::new(raw));
    engine.set_lyrics(slice.clone());
    frame(view);
    assert!(present(view, "dictionary-prompt"));
    slice.doc = Some(invented_long_english_doc());
    engine.set_lyrics(slice);
    frame(view);
    assert!(!present(view, "dictionary-prompt"));
}

#[gpui_kit::test]
fn layers_can_be_switched(cx: &mut TestAppContext) {
    let doc = invented_japanese_doc();
    let layers = AvailableLayers::of(&doc);
    assert!(layers.reading && layers.romanized && layers.translation);

    // Verify every furigana byte span lands on exact UTF-8 character boundaries and expected kanji.
    let first = &doc.lines[0];
    let readings: Vec<(&str, &str)> = first
        .ruby
        .iter()
        .map(|r| (&first.text[r.from as usize..r.to as usize], r.reading.as_str()))
        .collect();
    assert_eq!(
        readings,
        vec![("夜空", "よぞら"), ("光", "ひか"), ("小", "ちい"), ("灯", "あか")]
    );

    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Paused, 1_000));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(doc),
        layers: LyricLayers {
            reading: true,
            romanized: false,
            translation: false,
        },
        ..LyricsSlice::default()
    });
    prepare_cover(&engine);
    let (_, view) = open(cx, engine.clone(), true);

    view.update(|window, cx| window.click("lyrics-menu", cx));
    frame(view);
    let nodes = tree_nodes(view);
    for item in ["Reading", "Romanization", "Translation"] {
        assert!(has_menu_item(&nodes, item), "menu should include {item}");
    }

    // Move to "Romanization" (Reading -> Romanization) and toggle it on.
    view.simulate_keystrokes("down down");
    frame(view);
    view.simulate_keystrokes("enter");
    frame(view);

    let last = engine
        .intents()
        .last()
        .cloned()
        .expect("layer toggle dispatches SetLayers");
    assert_eq!(
        last,
        Intent::Lyrics(LyricsIntent::SetLayers {
            layers: LyricLayers {
                reading: true,
                romanized: true,
                translation: false,
            }
        })
    );

    // An unavailable layer is visible but cannot toggle the global preference.
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(invented_long_english_doc()),
        ..LyricsSlice::default()
    });
    frame(view);
    view.update(|window, cx| window.click("lyrics-menu", cx));
    frame(view);
    let plain_nodes = tree_nodes(view);
    assert!(has_menu_item(&plain_nodes, "Romanization"));
    for item in ["Reading", "Translation"] {
        assert!(
            !has_menu_item(&plain_nodes, item),
            "{item} must stay hidden when absent"
        );
    }
}

fn lyric_settings(percent: u8) -> SettingsSlice {
    SettingsSlice {
        values: Arc::new([(SettingKey::Ui("lyrics-size".into()), Value::from(percent))].into()),
        ..SettingsSlice::default()
    }
}

#[test]
fn lyric_sizes_scale_both_lines_after_layout() {
    for (width, standalone) in [(320.0, false), (640.0, false), (1_200.0, true)] {
        let (base, active) = font_sizes(width, standalone);
        for (percent, factor) in [(85, 0.85), (100, 1.0), (120, 1.2), (145, 1.45), (0, 1.0)] {
            assert_eq!(
                scaled_font_sizes(width, standalone, &lyric_settings(percent)),
                (base * factor, active * factor)
            );
        }
    }
}

#[gpui_kit::test]
fn lyrics_menu_changes_weight_while_paused(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_settings(lyric_settings(85));
    engine.set_playback(playback(PlayStatus::Paused, 1_000));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(invented_japanese_doc()),
        ..LyricsSlice::default()
    });
    prepare_cover(&engine);
    let (_, view) = open(cx, engine.clone(), true);
    view.update(|window, cx| window.click("lyrics-menu", cx));
    frame(view);
    assert!(has_menu_item(&tree_nodes(view), "Text style"));
    view.simulate_keystrokes("down down down down enter");
    frame(view);
    view.update(|window, cx| window.click("lyrics.bold", cx));
    frame(view);
    let saved = || {
        let Some(Intent::Settings(SettingsIntent::Set { key, value })) = engine.intents().pop() else {
            panic!("expected a saved lyric style");
        };
        assert_eq!(key, SettingKey::Ui("lyrics.style".into()));
        value
    };
    assert_eq!(saved()["original"]["bold"], true);
    assert_eq!(saved()["reading"]["bold"], false);

    let original = bounds_of(view, "lyrics-preview-first").size.height;
    view.update(|window, cx| window.click("lyrics-style-reading", cx));
    frame(view);
    assert!(bounds_of(view, "lyrics-preview-first").size.height < original);
    view.update(|window, cx| window.click("lyrics.italic", cx));
    frame(view);
    let slider = bounds_of(view, "lyrics-style-slider");
    let at = point(slider.right() - px(5.), slider.center().y);
    let before = engine.intents().len();
    view.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    frame(view);
    assert_eq!(engine.intents().len(), before);
    view.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    frame(view);
    assert_eq!(saved()["reading"]["scale"], 300);

    for (tab, option) in [
        ("lyrics-style-romanized", "lyrics.roomy"),
        ("lyrics-style-translation", "lyrics.bold"),
    ] {
        view.update(|window, cx| window.click(tab, cx));
        frame(view);
        view.update(|window, cx| window.click(option, cx));
        frame(view);
    }
    let prefs = saved();
    assert_eq!(prefs["original"]["bold"], true);
    assert_eq!(prefs["original"]["italic"], false);
    assert_eq!(prefs["reading"]["italic"], true);
    assert_eq!(prefs["reading"]["scale"], 300);
    assert_eq!(prefs["romanized"]["roomy"], true);
    assert_eq!(prefs["translation"]["bold"], true);
    assert!(prefs["translation"]["scale"].is_null());
    view.update(|window, cx| window.click("lyrics-reset-layer", cx));
    frame(view);
    assert_eq!(saved()["translation"]["bold"], false);
    assert_eq!(saved()["reading"]["scale"], 300);
    view.update(|window, cx| window.click("lyrics-style-original", cx));
    frame(view);
    assert_eq!(bounds_of(view, "lyrics-preview-first").size.height, original);

    let gap = |view: &mut VisualTestContext| {
        let first = bounds_of(view, "lyrics-preview-first");
        let second = bounds_of(view, "lyrics-preview-second");
        second.top() - first.bottom()
    };
    let regular = gap(view);
    view.update(|window, cx| window.click("lyrics.roomy", cx));
    frame(view);
    assert!(gap(view) > regular);
    view.update(|window, cx| window.click("lyrics-reset-style", cx));
    frame(view);
    assert!((gap(view) - regular).abs() <= px(1.));

    let wide = bounds_of(view, "lyrics-preview-first").size.height;
    view.simulate_resize(Size {
        width: px(420.),
        height: DESKTOP.height,
    });
    frame(view);
    assert!(bounds_of(view, "lyrics-preview-first").size.height < wide);
}

#[test]
fn custom_lyrics_follow_root_size_and_reject_invalid_scales() {
    for (percent, expected) in [(50, 8.), (200, 32.), (300, 48.)] {
        let settings = SettingsSlice {
            values: Arc::new(
                [
                    (SettingKey::Ui("font.size".into()), Value::from(16)),
                    (SettingKey::Ui("lyrics.scale".into()), Value::from(percent)),
                ]
                .into(),
            ),
            ..SettingsSlice::default()
        };
        assert_eq!(scaled_font_sizes(650., true, &settings), (expected, expected));
    }
    let invalid = SettingsSlice {
        values: Arc::new([(SettingKey::Ui("lyrics.scale".into()), Value::from(301))].into()),
        ..SettingsSlice::default()
    };
    assert_eq!(scaled_font_sizes(650., true, &invalid), font_sizes(650., true));
}

#[gpui_kit::test]
fn second_voice_and_background(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Paused, 9_500));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(invented_word_doc()),
        ..LyricsSlice::default()
    });
    prepare_cover(&engine);
    let (_, view) = open(cx, engine, true);

    let main_line = bounds_of(view, ("lyrics-line", 0usize));
    let second_line = bounds_of(view, ("lyrics-line", 2usize));
    let bg_line = bounds_of(view, ("lyrics-line", 3usize));
    assert_eq!(main_line.size.width, second_line.size.width);
    assert!(
        voice_font_size(28.0, Voice::Background) < voice_font_size(28.0, Voice::Main),
        "background vocals render smaller than main lines"
    );
    assert!(
        bg_line.size.height <= main_line.size.height,
        "background vocal row stays compact"
    );
}

#[gpui_kit::test]
fn resize_keeps_the_active_line_in_place(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Paused, 27_000));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(invented_word_doc()),
        ..LyricsSlice::default()
    });
    prepare_cover(&engine);
    let (_, view) = open(cx, engine, true);

    let active_idx = 6usize;
    let check_anchor = |view: &mut VisualTestContext, label: &str| {
        let scroller = bounds_of(view, "lyrics-scroll");
        let active = bounds_of(view, ("lyrics-line", active_idx));
        let ratio = f32::from(active.center().y - scroller.top()) / f32::from(scroller.size.height);
        assert!(
            (ratio - 0.40).abs() < 0.08,
            "{label}: active line sits at {ratio:.2} of container height, expected ~0.40"
        );
    };
    check_anchor(view, "desktop");

    view.simulate_resize(Size {
        width: px(900.0),
        height: px(560.0),
    });
    frame(view);
    frame(view);
    check_anchor(view, "resized shorter");

    view.simulate_resize(Size {
        width: px(400.0),
        height: px(560.0),
    });
    frame(view);
    check_anchor(view, "resized narrower");

    // Direct math check for anchor clamping.
    let anchored = active_anchor_y(100.0, 500.0, 600.0, 40.0, 800.0);
    assert!((anchored - (-320.0)).abs() < 0.01);
}

#[gpui_kit::test]
fn unsynced_is_a_quiet_page(cx: &mut TestAppContext) {
    let unsynced = Arc::new(LyricsDoc {
        origin: LyricsOrigin::User,
        sync: SyncLevel::None,
        lang: Some("en".into()),
        lines: vec![
            line(0, 0, "First calm verse without any time stamps", Voice::Main),
            line(0, 0, "Second calm verse beneath the same soft light", Voice::Main),
        ],
        credits: Vec::new(),
    });
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Playing, 12_000));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(unsynced.clone()),
        ..LyricsSlice::default()
    });
    prepare_cover(&engine);
    let (_, view) = open(cx, engine.clone(), false);

    assert!(present(view, "lyrics-unsynced"));
    assert!(!present(view, "lyrics-synced"));
    assert!(!present(view, "lyrics-back-to-now"));
    assert_eq!(line_opacity(5, false, false), 1.0);
    assert_eq!(blur_tier(3, false, false), BlurTier::None);

    let timing = Timing::new(unsynced.clone(), 0);
    assert_eq!(
        frame_wait_ms(&unsynced, &timing, 12_000, 0, Cursor::default(), 1.0),
        None
    );

    // Clicking an unsynced line does not seek.
    let before = engine.intents().len();
    view.update(|window, cx| window.click(("lyrics-line", 1usize), cx));
    frame(view);
    assert_eq!(engine.intents().len(), before);
}

#[gpui_kit::test]
fn not_found_offers_search_and_paste(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Paused, 0));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::NotFound,
        ..LyricsSlice::default()
    });
    prepare_cover(&engine);
    let (_, view) = open(cx, engine.clone(), true);

    assert!(present(view, "lyrics-not-found"));
    assert!(present(view, "lyrics-search"));
    assert!(present(view, "lyrics-paste"));

    // Search dialog pre-fills track artist and title and dispatches LyricsIntent::Search.
    view.update(|window, cx| window.click("lyrics-search", cx));
    frame(view);
    view.update(|window, cx| window.click("lyrics-search-submit", cx));
    frame(view);
    assert_eq!(
        engine.intents().last().cloned(),
        Some(Intent::Lyrics(LyricsIntent::Search {
            artist: "Harbor Trio".into(),
            title: "Paper Lanterns".into(),
        }))
    );

    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Loading,
        ..LyricsSlice::default()
    });
    frame(view);
    assert!(present(view, "lyrics-loading"));
    assert!(has_label(&tree_nodes(view), "Searching for lyrics…"));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::NotFound,
        ..LyricsSlice::default()
    });
    frame(view);
    assert!(
        tree_nodes(view)
            .iter()
            .any(|node| node.to_string().contains("No lyrics found on search"))
    );

    // Paste dialog targets the track that opened it.
    view.update(|window, cx| window.click("lyrics-paste", cx));
    frame(view);
    assert!(!present(view, "lyrics-paste-clear"));
    view.update(|window, cx| window.click("lyrics-paste-save", cx));
    frame(view);
    assert!(present(view, "lyrics-paste-save"));
    assert!(
        !engine
            .intents()
            .iter()
            .any(|intent| matches!(intent, Intent::Lyrics(LyricsIntent::SetTrackText { .. })))
    );
    view.simulate_input("Made up line for pasting");
    frame(view);
    view.update(|window, cx| window.click("lyrics-paste-save", cx));
    frame(view);
    let last = engine.intents().last().cloned().expect("save dispatches SetText");
    assert_eq!(
        last,
        Intent::Lyrics(LyricsIntent::SetTrackText {
            track: TRACK_ID,
            body: "Made up line for pasting".into(),
        })
    );
}

#[gpui_kit::test]
fn manual_hits_are_selectable_without_an_automatic_match(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Paused, 0));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::NotFound,
        choices: vec![LyricsChoice {
            key: "recording-17".into(),
            origin: LyricsOrigin::Lrclib,
            sync: SyncLevel::Line,
            lang: None,
            found_as: Some("Studio Ensemble - Paper Lanterns".into()),
        }],
        ..LyricsSlice::default()
    });
    prepare_cover(&engine);
    let (_, view) = open(cx, engine.clone(), true);
    assert!(!present(view, "lyrics-not-found"));
    assert!(present(view, "lyrics-search-results"));
    let at = bounds_of(view, ("lyrics-search-hit", 0usize)).center();
    view.simulate_click(at, gpui_kit::Modifiers::none());
    frame(view);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Lyrics(LyricsIntent::Select {
            key: "recording-17".into()
        }))
    );
}

#[gpui_kit::test]
fn instrumental_is_a_quiet_page(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Paused, 0));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Instrumental,
        ..LyricsSlice::default()
    });
    prepare_cover(&engine);
    let (ui, view) = open(cx, engine, true);

    assert!(present(view, "lyrics-instrumental"));
    assert!(has_label(&tree_nodes(view), "Instrumental"));
    view.update(|window, cx| window.click("lyrics-visualiser", cx));
    assert_eq!(view.update(|_, cx| ui.nav.current(cx).kind), RouteKind::Visualizer);
}

#[gpui_kit::test]
fn menu_offers_choices_offset_and_refetch(cx: &mut TestAppContext) {
    let doc = invented_word_doc();
    let choices = vec![
        LyricsChoice {
            key: "lrclib-1".into(),
            origin: LyricsOrigin::Lrclib,
            sync: SyncLevel::Word,
            lang: Some("en".into()),
            found_as: Some("Harbor Trio - Paper Lanterns".into()),
        },
        LyricsChoice {
            key: "sidecar-2".into(),
            origin: LyricsOrigin::Sidecar,
            sync: SyncLevel::Line,
            lang: Some("en".into()),
            found_as: None,
        },
    ];
    assert_eq!(active_choice_key(&doc, &choices), Some("lrclib-1"));

    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Paused, 1_500));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(doc),
        choices,
        offset_ms: 0,
        ..LyricsSlice::default()
    });
    prepare_cover(&engine);
    let (_, view) = open(cx, engine.clone(), true);

    assert!(present(view, "lyrics-search-online"));
    assert!(present(view, "lyrics-source-online"));
    view.update(|window, cx| window.click("lyrics-source-local", cx));
    frame(view);
    assert_eq!(
        engine.intents().last().cloned(),
        Some(Intent::Lyrics(LyricsIntent::Select {
            key: "sidecar-2".into(),
        }))
    );
    view.update(|window, cx| window.click("lyrics-menu", cx));
    frame(view);
    let nodes = tree_nodes(view);
    assert!(has_menu_item(&nodes, "Adjust timing"));
    assert!(has_menu_item(&nodes, "Look again"));
}

#[test]
fn reduced_motion() {
    assert_eq!(blur_tier(0, true, false), BlurTier::None);
    assert_eq!(blur_tier(1, true, false), BlurTier::Soft);
    assert_eq!(blur_tier(3, true, false), BlurTier::Strong);

    // With reduced motion enabled, every distance has zero blur.
    for distance in -6_i64..=6 {
        assert_eq!(blur_tier(distance, true, true), BlurTier::None);
    }
}

fn render_shot(
    doc: Arc<LyricsDoc>,
    position_ms: u32,
    layers: LyricLayers,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Paused, position_ms));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(doc),
        layers,
        ..LyricsSlice::default()
    });
    prepare_cover(&engine);
    let base = theme(ThemeMode::Dark);
    set_theme(
        &ThemeSlice {
            reduce_motion: true,
            backdrop: Some(COVER_ID),
            accent: Accent::Auto,
            ..base
        },
        cx,
    );
    backdrop::set_image(COVER_ID, cover_image(), cx);
    let ui = UiCx {
        engine,
        nav: Nav::new(route(RouteKind::Lyrics), cx),
    };
    ui.share(cx);
    let mut reg = Registry::default();
    au_ui_player::lyrics::register(&mut reg);
    reg.install(cx);
    Registry::open(route(RouteKind::Lyrics), &ui, window, cx)
}

#[test]
fn pictures_of_lyrics() {
    let all_layers = LyricLayers {
        reading: true,
        romanized: true,
        translation: true,
    };
    shot(
        "lyrics/japanese-all-layers",
        DESKTOP,
        ThemeMode::Dark,
        move |window, cx| render_shot(invented_japanese_doc(), 4_500, all_layers, window, cx),
    );
    au_ui_kit::testing::shot_after(
        "lyrics/options",
        gpui_kit::size(px(440.), px(470.)),
        ThemeMode::Dark,
        move |window, cx| render_shot(invented_japanese_doc(), 4500, all_layers, window, cx),
        |w, cx| w.click("lyrics-menu", cx),
    );
    au_ui_kit::testing::shot_after(
        "lyrics/timing",
        DESKTOP,
        ThemeMode::Dark,
        move |window, cx| render_shot(invented_word_doc(), 5450, LyricLayers::default(), window, cx),
        |w, cx| w.click("lyrics-timing", cx),
    );
    shot(
        "lyrics/word-sync-mid-word",
        DESKTOP,
        ThemeMode::Dark,
        move |window, cx| render_shot(invented_word_doc(), 5_450, LyricLayers::default(), window, cx),
    );
    shot(
        "lyrics/long-english-lines",
        DESKTOP,
        ThemeMode::Dark,
        move |window, cx| render_shot(invented_long_english_doc(), 6_000, LyricLayers::default(), window, cx),
    );
}

fn open_timing(cx: &mut TestAppContext) -> (Arc<FakeEngine>, &mut VisualTestContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Paused, 1500));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(invented_word_doc()),
        timing_key: Some("version".into()),
        ..Default::default()
    });
    prepare_cover(&engine);
    let (_, view) = open(cx, engine.clone(), true);
    view.update(|window, cx| window.click("lyrics-timing", cx));
    frame(view);
    (engine, view)
}

#[gpui_kit::test]
fn floating_player_keeps_the_full_lyrics_backdrop_but_shortens_the_scroller(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Paused, 1500));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(invented_word_doc()),
        ..Default::default()
    });
    let (ui, view) = open(cx, engine, true);
    let page = bounds_of(view, "lyrics-view");
    let scroll = bounds_of(view, "lyrics-scroll");
    for inset in [124., 88., 0.] {
        view.update(|window, cx| {
            ui.nav.set_player_inset(px(inset), cx);
            window.refresh();
        });
        frame(view);
        assert_eq!(bounds_of(view, "lyrics-view"), page);
        let visible = bounds_of(view, "lyrics-scroll");
        assert_eq!(visible.top(), scroll.top());
        assert_eq!(visible.bottom(), scroll.bottom() - px(inset));
    }
}

#[gpui_kit::test]
fn timing_is_adjustable_without_reopening_the_menu(cx: &mut TestAppContext) {
    let (engine, view) = open_timing(cx);
    // The engine uses positive offsets for earlier lyrics, the opposite of a delay.
    for (id, offset_ms, drift_percent) in [
        ("lyrics-step--500", 500, 0),
        ("lyrics-step--100", 600, 0),
        ("lyrics-step-100", 500, 0),
        ("lyrics-speed-faster", 500, 1),
        ("lyrics-speed-faster", 500, 2),
        ("lyrics-speed-slower", 500, 1),
        ("lyrics-step-500", 0, 1),
        ("lyrics-step-500", -500, 1),
        ("lyrics-timing-reset", 0, 0),
    ] {
        view.update(|w, cx| w.click(id, cx));
        frame(view);
        assert_eq!(
            engine.intents().last(),
            Some(&Intent::Lyrics(LyricsIntent::SetTiming {
                track: TRACK_ID,
                key: "version".into(),
                offset_ms,
                drift_percent,
            }))
        );
        if drift_percent == 1 && offset_ms == 500 {
            let mut doc = invented_word_doc();
            au_lyrics::timing::retime(Arc::make_mut(&mut doc), &invented_word_doc(), drift_percent);
            engine.set_lyrics(LyricsSlice {
                track: Some(TRACK_ID),
                state: LyricsState::Ready,
                doc: Some(doc),
                timing_key: Some("version".into()),
                offset_ms,
                drift_percent,
                ..Default::default()
            });
            frame(view);
        }
        assert!(present(view, "lyrics-timing-panel"));
    }
    engine.set_lyrics(LyricsSlice::default());
    frame(view);
    assert!(!present(view, "lyrics-timing-panel"));
    assert!(!present(view, "lyrics-timing"));
}

#[gpui_kit::test]
fn timing_sliders_save_on_release_and_preserve_the_other_value(cx: &mut TestAppContext) {
    let (engine, view) = open_timing(cx);
    let delay = bounds_of(view, "lyrics-delay-slider");
    let at = point(delay.right() - px(5.), delay.center().y);
    view.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    frame(view);
    assert!(engine.intents().is_empty());
    view.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    frame(view);
    let speed = bounds_of(view, "lyrics-speed-slider");
    view.simulate_click(point(speed.left() + px(5.), speed.center().y), Modifiers::none());
    frame(view);
    assert_eq!(engine.intents().len(), 2);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Lyrics(LyricsIntent::SetTiming {
            track: TRACK_ID,
            key: "version".into(),
            offset_ms: -5000,
            drift_percent: -50,
        }))
    );
}

#[gpui_kit::test]
fn timing_floats_below_the_trigger_and_dismisses_without_reflow(cx: &mut TestAppContext) {
    let (_, view) = open_timing(cx);
    let scroll = bounds_of(view, "lyrics-scroll");
    let panel = bounds_of(view, "lyrics-timing-panel");
    let trigger = bounds_of(view, "lyrics-timing");
    assert!(panel.top() >= trigger.bottom());
    assert!(
        (panel.right() - trigger.right()).abs() < px(2.),
        "panel {panel:?} trigger {trigger:?} column {scroll:?}"
    );
    for action in ["lyrics-timing-done", "lyrics-timing-close", "escape", "outside"] {
        match action {
            "escape" => view.simulate_keystrokes("escape"),
            "outside" => view.simulate_click(point(px(4.), px(4.)), Modifiers::none()),
            id => view.update(|window, cx| window.click(id, cx)),
        }
        frame(view);
        assert!(!present(view, "lyrics-timing-panel"), "{action}");
        assert_eq!(bounds_of(view, "lyrics-scroll"), scroll);
        view.update(|window, cx| window.click("lyrics-timing", cx));
        frame(view);
        assert!(present(view, "lyrics-timing-panel"));
    }
}

#[gpui_kit::test]
fn timing_from_more_fits_a_narrow_window(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Paused, 1500));
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(invented_japanese_doc()),
        timing_key: Some("version".into()),
        ..Default::default()
    });
    let (_, view) = open(cx, engine, true);
    view.simulate_resize(gpui_kit::size(px(280.), px(540.)));
    frame(view);
    view.update(|window, cx| window.click("lyrics-menu", cx));
    frame(view);
    // Three layer choices, Text style, then Adjust timing.
    view.simulate_keystrokes("down down down down down enter");
    frame(view);
    let panel = bounds_of(view, "lyrics-timing-panel");
    assert!(panel.left() >= px(0.) && panel.right() <= px(280.));
    assert!(panel.top() >= px(0.) && panel.bottom() <= px(540.));
    for id in [
        "lyrics-step--500",
        "lyrics-step-500",
        "lyrics-speed-faster",
        "lyrics-timing-done",
    ] {
        let button = bounds_of(view, id);
        assert!(button.left() >= panel.left() && button.right() <= panel.right(), "{id}");
    }
    view.simulate_keystrokes("escape");
    frame(view);
    assert!(!present(view, "lyrics-timing-panel"));
}

#[gpui_kit::test]
fn narrow_header_wraps_actions_after_the_title(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut playing = playback(PlayStatus::Paused, 1_000);
    playing.track = Some(track("A lantern crossing the long river at dusk", "Harbor Trio"));
    engine.set_playback(playing);
    engine.set_lyrics(LyricsSlice {
        track: Some(TRACK_ID),
        state: LyricsState::Ready,
        doc: Some(invented_word_doc()),
        ..LyricsSlice::default()
    });
    let (_, view) = open(cx, engine, true);
    view.simulate_resize(Size {
        width: px(280.),
        height: px(600.),
    });
    frame(view);
    let title = bounds_of(view, "lyrics-heading-block");
    let action = bounds_of(view, "lyrics-practice");
    assert!(title.size.width > px(140.), "{title:?}");
    assert!(action.top() >= title.bottom(), "{action:?} after {title:?}");
}

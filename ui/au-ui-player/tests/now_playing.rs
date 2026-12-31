//! The calm Now Playing page: simple controls, frosted side panels, customise dialog, bookmarks and stats for nerds.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use au_contracts::audio::{EqCurve, OutputDevice, OutputKind, PcmTap, Span, TapInfo};
use au_contracts::engine::{
    Bookmark, CoverData, EngineApi, Intent, LibraryIntent, Notice, PlayStatus, PlaybackIntent, PlaybackSlice, Query,
    QueryResult, SettingKey, SettingsIntent, SettingsSlice, Slices, ThemeSlice, UiRequest,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Accent;
use au_contracts::ids::{ArtistId, BookmarkId, CoverId, SourceId, TrackId, VersionId};
use au_contracts::model::{
    ArtistRef, AudioFormat, Availability, Codec, ReplayGain, Track, TrackState, TrackVersion, Trim,
};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::rt::BoxFut;
use au_contracts::theme::{Rgba, ThemeMode, ThemeTokens};
use au_contracts::widget::WidgetFrame;
use au_testkit::FakeEngine;
use au_ui_kit::backdrop;
use au_ui_kit::controls::{field, field_state};
use au_ui_kit::testing::{DESKTOP, shot, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme};
use au_ui_player::nerds::{self, Facts};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyView, App, AppContext, Bounds, Context, ElementId, Entity, IntoElement, ParentElement, Pixels, Render, Size,
    Styled, TestAppContext, VisualTestContext, Window, div, px, text,
};
use serde_json::Value;
use tokio::sync::{oneshot, watch};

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

fn flac() -> AudioFormat {
    AudioFormat {
        codec: Codec::Flac,
        sample_rate_hz: Some(96_000),
        bit_depth: Some(24),
        channels: Some(2),
        bitrate_kbps: Some(2914),
    }
}

fn covered_track(title: &str) -> Track {
    Track {
        id: TrackId(7),
        title: title.to_owned(),
        artists: vec![
            ArtistRef {
                id: ArtistId(1),
                name: "The Testers".into(),
            },
            ArtistRef {
                id: ArtistId(2),
                name: "Morning Choir".into(),
            },
        ],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 240_000,
        cover: Some(CoverId(41)),
        versions: vec![TrackVersion {
            id: VersionId(5),
            source: SourceId(1),
            item: "first-light/02.flac".into(),
            title: title.to_owned(),
            album: None,
            format: flac(),
            size_bytes: Some(88_000_000),
            availability: Availability::Local,
            gain: ReplayGain::default(),
        }],
        state: TrackState {
            liked: true,
            ..TrackState::default()
        },
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn slice_with(track: Option<Track>) -> PlaybackSlice {
    PlaybackSlice {
        status: PlayStatus::Paused,
        play: 4,
        version: track.as_ref().map(|_| VersionId(5)),
        format: track.as_ref().map(|_| flac()),
        track,
        position_ms: 62_000,
        at_mono_ms: 0,
        duration_ms: 240_000,
        output: Some(OutputDevice {
            key: "speakers".into(),
            name: "Speakers".into(),
            kind: OutputKind::Speakers,
            is_default: true,
            sample_rate_hz: Some(96_000),
        }),
        ..PlaybackSlice::default()
    }
}

/// A cover with two coloured halves and simple shapes, as RGBA bytes.
fn cover_image() -> image::RgbaImage {
    const SIDE: u32 = 512;
    let mut canvas = image::RgbaImage::new(SIDE, SIDE);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let colour = if x * 10 + y * 3 < SIDE * 5 {
                [218, 66, 134, 255]
            } else {
                [72, 206, 162, 255]
            };
            canvas.put_pixel(x, y, image::Rgba(colour));
        }
    }
    canvas
}

fn cover_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(cover_image())
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("the cover PNG is written");
    bytes
}

fn prepare(engine: &FakeEngine) {
    let bytes = cover_png();
    for px in [64_u32, 128, 256, 512, 1024] {
        engine.answer(
            Query::Cover { id: CoverId(41), px },
            QueryResult::Cover(CoverData::Bytes(bytes.clone())),
        );
    }
}

fn album_theme(mode: ThemeMode, reduce_motion: bool) -> ThemeSlice {
    let base = theme(mode);
    let mut tokens: ThemeTokens = *base.tokens;
    if mode == ThemeMode::Light {
        tokens.accent = Rgba(0x9E265EFF);
        tokens.accent_ink = Rgba(0xFFFFFFFF);
        tokens.accent_soft = Rgba(0xF6D6E4FF);
        tokens.accent_soft_ink = Rgba(0x3D0B22FF);
    } else {
        tokens.accent = Rgba(0xF284B6FF);
        tokens.accent_ink = Rgba(0x3B0C23FF);
        tokens.accent_soft = Rgba(0x4A2637FF);
        tokens.accent_soft_ink = Rgba(0xFFD9E9FF);
    }
    ThemeSlice {
        mode,
        accent: Accent::Auto,
        tokens: Arc::new(tokens),
        reduce_motion,
        backdrop: Some(CoverId(41)),
        ..base
    }
}

fn neutral_theme(mode: ThemeMode) -> ThemeSlice {
    let base = theme(mode);
    let mut tokens: ThemeTokens = *base.tokens;
    if mode == ThemeMode::Light {
        tokens.accent = Rgba(0x1C1E24FF);
        tokens.accent_ink = Rgba(0xFAFAFCFF);
        tokens.accent_soft = Rgba(0xE4E7EDFF);
        tokens.accent_soft_ink = Rgba(0x1C1E24FF);
    } else {
        tokens.accent = Rgba(0xE6E8EDFF);
        tokens.accent_ink = Rgba(0x141519FF);
        tokens.accent_soft = Rgba(0x262931FF);
        tokens.accent_soft_ink = Rgba(0xE2E5ECFF);
    }
    ThemeSlice {
        mode,
        accent: Accent::Neutral,
        tokens: Arc::new(tokens),
        reduce_motion: true,
        backdrop: Some(CoverId(41)),
        ..base
    }
}

fn with_settings(engine: &FakeEngine, settings: Value) {
    let mut values = BTreeMap::new();
    values.insert(SettingKey::Ui("now-playing".into()), settings);
    engine.set_settings(SettingsSlice {
        values: Arc::new(values),
        ..SettingsSlice::default()
    });
}

fn open(
    cx: &mut TestAppContext,
    engine: Arc<dyn EngineApi>,
    reduce_motion: bool,
    configure: impl FnOnce(&mut Registry),
) -> (UiCx, &mut VisualTestContext) {
    cx.update(|cx| {
        if !cx.has_global::<Registry>() {
            au_ui_kit::init(cx);
        }
        set_theme(&album_theme(ThemeMode::Dark, reduce_motion), cx);
    });
    let mut reg = Registry::default();
    au_ui_player::now_playing::register(&mut reg);
    configure(&mut reg);
    cx.update(|cx| reg.install(cx));
    let ui = cx.update(|cx| {
        let ui = UiCx {
            engine,
            nav: Nav::new(route(RouteKind::Player), cx),
        };
        ui.share(cx);
        ui
    });
    let page_ui = ui.clone();
    let (_, view) = cx.add_window_view(|window, cx| {
        let page = Registry::open(route(RouteKind::Player), &page_ui, window, cx);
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
    serde_json::from_str(&json).expect("the tree is JSON")
}

fn tree_nodes(cx: &mut VisualTestContext) -> Vec<Value> {
    let tree = tree(cx);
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

fn button(found: &[Value], name: &str) -> Option<Value> {
    found
        .iter()
        .find(|node| node["aria"]["role"].as_str() == Some("Button") && node["aria"]["label"].as_str() == Some(name))
        .cloned()
}

fn format(codec: Codec, depth: Option<u8>, rate: Option<u32>, bitrate: Option<u32>) -> Option<AudioFormat> {
    Some(AudioFormat {
        codec,
        sample_rate_hz: rate,
        bit_depth: depth,
        channels: None,
        bitrate_kbps: bitrate,
    })
}

#[gpui_kit::test]
fn muted_volume_keeps_its_level_and_moving_it_unmutes(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut playback = slice_with(Some(covered_track("Morning Rain")));
    playback.dsp.muted = true;
    playback.dsp.volume = 0.6;
    engine.set_playback(playback);
    prepare(&engine);
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    let nodes = tree_nodes(view);
    assert!(button(&nodes, "Unmute").is_some());
    let volume = nodes
        .iter()
        .find(|node| node["aria"]["role"] == "Slider" && node["aria"]["label"] == "Volume")
        .expect("volume stays adjustable");
    assert!((volume["aria"]["numeric_value"].as_f64().expect("level") - 60.0).abs() < 0.01);
    let at = bounds_of(view, "now-playing-volume").center();
    view.simulate_click(at, gpui_kit::Modifiers::none());
    frame(view);
    let sent = engine.intents();
    assert!(sent.iter().any(
        |intent| matches!(intent, Intent::Playback(PlaybackIntent::SetVolume { value }) if (*value - 0.5).abs() < 0.02)
    ));
    assert!(sent.contains(&Intent::Playback(PlaybackIntent::SetMuted { on: false })));
}

#[gpui_kit::test]
fn unknown_length_has_elapsed_time_without_a_false_seek_target(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut playback = slice_with(Some(covered_track("Morning Rain")));
    playback.duration_ms = 0;
    engine.set_playback(playback.clone());
    prepare(&engine);
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    let nodes = tree_nodes(view);
    assert!(labelled(&nodes, "1:02"));
    assert!(
        !nodes
            .iter()
            .any(|node| node["aria"]["role"] == "Slider" && node["aria"]["label"] == "Seek")
    );
    assert!(waveform_requests(&engine).is_empty());
    playback.duration_ms = 240_000;
    engine.set_playback(playback);
    frame(view);
    let nodes = tree_nodes(view);
    assert!(labelled(&nodes, "4:00"));
    assert!(
        nodes
            .iter()
            .any(|node| node["aria"]["label"] == "Seek" && node["aria"]["numeric_value"].as_f64() == Some(62_000.0))
    );
}

#[gpui_kit::test]
fn releasing_an_old_drag_does_not_seek_the_next_play(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton};

    let engine = FakeEngine::new();
    let mut playing = slice_with(Some(covered_track("Morning Rain")));
    engine.set_playback(playing.clone());
    prepare(&engine);
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    let at = bounds_of(view, "now-playing-track").center();
    view.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    frame(view);
    assert!(labelled(&tree_nodes(view), "2:00"));
    playing.play += 1;
    playing.position_ms = 5_000;
    engine.set_playback(playing);
    frame(view);
    view.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    frame(view);
    assert!(labelled(&tree_nodes(view), "0:05"));
    assert!(
        !engine
            .intents()
            .iter()
            .any(|intent| matches!(intent, Intent::Playback(PlaybackIntent::SeekTo { .. })))
    );
}

#[gpui_kit::test]
fn player_is_simple(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    prepare(&engine);
    let (_, view) = open(cx, engine, true, |_| {});

    for visible in [
        "now-playing-cover",
        "now-playing-title",
        "now-playing-track",
        "now-playing-shuffle-slot",
        "now-playing-previous-slot",
        "now-playing-play-slot",
        "now-playing-next-slot",
        "now-playing-repeat-slot",
        "now-playing-like-slot",
        "now-playing-volume",
        "now-playing-visualiser",
        "now-playing-lyrics-slot",
        "now-playing-queue-slot",
        "now-playing-more-slot",
    ] {
        assert!(present(view, visible), "expected {visible} on the calm player page");
    }

    for hidden in [
        "now-playing-layout",
        "now-playing-nerds",
        "now-playing-bookmark",
        "now-playing-lyrics",
        "now-playing-queue",
    ] {
        assert!(!present(view, hidden), "{hidden} must stay hidden by default");
    }

    let shown = tree_nodes(view);
    for name in [
        "Like",
        "Audio information",
        "Shuffle",
        "Previous song",
        "Play",
        "Next song",
        "Repeat",
        "Mute",
        "Visualiser panel",
        "Lyrics",
        "Queue",
        "More",
    ] {
        assert!(button(&shown, name).is_some(), "missing button {name}");
    }

    let menu = more(view);
    for item in [
        "Add bookmark",
        "Visualiser panel",
        "Visualiser",
        "Audio information",
        "Customise",
    ] {
        assert!(
            menu.iter().any(|node| node["label"].as_str() == Some(item)),
            "More menu should contain {item}: {menu:#?}"
        );
    }
}

#[gpui_kit::test]
fn instrumental_panel_is_compact_and_keeps_the_actions_in_one_row(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(slice_with(Some(covered_track("Quiet hours"))));
    engine.set_lyrics(au_contracts::engine::LyricsSlice {
        track: Some(TrackId(7)),
        state: au_contracts::lyrics::LyricsState::Instrumental,
        ..Default::default()
    });
    prepare(&engine);
    with_settings(&engine, serde_json::json!({ "panel": "lyrics" }));
    let (_, view) = open(cx, engine.clone(), true, au_ui_player::lyrics::register);
    assert!(present(view, "lyrics-instrumental"));
    let panel = bounds_of(view, "now-playing-lyrics");
    assert!(panel.size.height <= px(360.0));
    let actions = bounds_of(view, "lyrics-panel-header");
    assert_eq!(actions.top(), panel.top());
    engine.set_lyrics(au_contracts::engine::LyricsSlice {
        track: Some(TrackId(7)),
        state: au_contracts::lyrics::LyricsState::NotFound,
        ..Default::default()
    });
    frame(view);
    assert!(bounds_of(view, "now-playing-lyrics").size.height > panel.size.height);
    view.update(|window, cx| window.click("now-playing-panel-close", cx));
    frame(view);
    assert!(!present(view, "now-playing-lyrics"));
}

#[gpui_kit::test]
fn panel_buttons_switch_in_place_even_when_the_cover_is_hidden(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    prepare(&engine);
    let (ui, view) = open(cx, engine, true, |reg| {
        au_ui_player::visualizer::register(reg);
        reg.view(RouteKind::Lyrics, slot_page);
        reg.view(RouteKind::Queue, slot_page);
    });
    let select = |view: &mut VisualTestContext, id: &'static str, active: &str| {
        view.update(|window, cx| window.click(id, cx));
        frame(view);
        assert_eq!(view.update(|_, cx| ui.nav.current(cx).kind), RouteKind::Player);
        let nodes = tree_nodes(view);
        for (label, panel) in [
            ("Visualiser panel", "now-playing-visualizer-panel"),
            ("Lyrics", "now-playing-lyrics"),
            ("Queue", "now-playing-queue"),
        ] {
            let toggle = button(&nodes, label).unwrap_or_else(|| panic!("missing {label} toggle"));
            assert_eq!(
                toggle["aria"]["toggled"],
                if active == label { "True" } else { "False" }
            );
            assert_eq!(present(view, panel), active == label);
        }
    };

    select(view, "now-playing-visualiser", "Visualiser panel");
    assert!(present(view, "visualizer-picture"));
    assert!(bounds_of(view, "now-playing-cover").right() <= bounds_of(view, "now-playing-visualizer-panel").left());
    view.simulate_resize(Size {
        width: px(320.),
        height: px(700.),
    });
    frame(view);
    frame(view);
    assert!(!present(view, "now-playing-cover"));
    assert!(bounds_of(view, "now-playing-queue-toggle").right() <= bounds_of(view, "now-playing-panel-close").left());
    select(view, "now-playing-lyrics-toggle", "Lyrics");
    select(view, "now-playing-queue-toggle", "Queue");
    select(view, "now-playing-visualiser", "Visualiser panel");
    select(view, "now-playing-visualiser", "");
    assert!(present(view, "now-playing-cover"));
}

#[gpui_kit::test]
fn lyrics_and_queue_open_beside_the_cover(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    prepare(&engine);
    let saved = {
        let (_, view) = open(cx, engine.clone(), true, |reg| {
            reg.view(RouteKind::Lyrics, slot_page);
            reg.view(RouteKind::Queue, slot_page);
        });
        assert!(!present(view, "now-playing-lyrics"));
        assert!(!present(view, "now-playing-queue"));

        // Open lyrics by mouse.
        view.update(|window, cx| window.click("now-playing-lyrics-toggle", cx));
        frame(view);
        assert!(present(view, "now-playing-lyrics"));
        assert!(labelled(&tree_nodes(view), "Lyrics slot"));
        let cover_b = bounds_of(view, "now-playing-cover");
        let panel_b = bounds_of(view, "now-playing-lyrics");
        assert!(cover_b.right() <= panel_b.left(), "lyrics panel opens beside the cover");

        // Switch to queue by mouse.
        view.update(|window, cx| window.click("now-playing-queue-toggle", cx));
        frame(view);
        assert!(!present(view, "now-playing-lyrics"));
        assert!(present(view, "now-playing-queue"));
        assert!(labelled(&tree_nodes(view), "Queue slot"));

        // Close by panel close button.
        view.update(|window, cx| window.click("now-playing-panel-close", cx));
        frame(view);
        assert!(!present(view, "now-playing-queue"));

        // Toggle lyrics and queue by key.
        view.simulate_keystrokes("l");
        frame(view);
        assert!(present(view, "now-playing-lyrics"));
        view.simulate_keystrokes("q");
        frame(view);
        assert!(present(view, "now-playing-queue"));
        view.simulate_keystrokes("escape");
        frame(view);
        assert!(!present(view, "now-playing-queue"));
        view.simulate_keystrokes("l");
        frame(view);
        assert!(present(view, "now-playing-lyrics"));

        let last = engine.intents().last().cloned().expect("panel choice is saved");
        let Intent::Settings(SettingsIntent::Set { key, value }) = last else {
            panic!("expected settings intent");
        };
        assert_eq!(key, SettingKey::Ui("now-playing".into()));
        assert_eq!(value["panel"], serde_json::json!("lyrics"));
        value
    };

    // Restores saved panel choice after reopening.
    engine.set_settings(SettingsSlice {
        values: Arc::new(BTreeMap::from([(SettingKey::Ui("now-playing".into()), saved)])),
        ..SettingsSlice::default()
    });
    let (_, view) = open(cx, engine.clone(), true, |reg| {
        reg.view(RouteKind::Lyrics, slot_page);
    });
    assert!(present(view, "now-playing-lyrics"), "saved panel choice is restored");

    // Legacy five-layout setting with "layout": "queue" also opens the queue panel.
    with_settings(&engine, serde_json::json!({ "layout": "queue" }));
    let (_, view) = open(cx, engine, true, |reg| {
        reg.view(RouteKind::Queue, slot_page);
    });
    assert!(present(view, "now-playing-queue"), "legacy layout restores queue panel");
}

#[gpui_kit::test]
fn hidden_elements_stay_hidden(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    prepare(&engine);
    let saved = {
        let (_, view) = open(cx, engine.clone(), true, |_| {});
        assert!(present(view, "now-playing-title"), "the title is there at first");
        open_customise(view);

        let dialog = tree_nodes(view);
        assert!(
            dialog
                .iter()
                .any(|node| node["aria"]["role"] == "Dialog" && node["aria"]["label"] == "Customise player"),
            "Customise dialog should open: {dialog:#?}"
        );
        view.update(|window, cx| window.click(("customise-element-slot", 1usize), cx));
        frame(view);
        assert!(
            !present(view, "now-playing-title"),
            "turning off Title hides it at once"
        );
        let last = engine.intents().last().cloned().expect("a setting is saved");
        let Intent::Settings(SettingsIntent::Set { key, value }) = last else {
            panic!("expected a setting to be saved");
        };
        assert_eq!(key, SettingKey::Ui("now-playing".into()));
        assert_eq!(value["hidden"], serde_json::json!(["title"]));
        value
    };
    engine.set_settings(SettingsSlice {
        values: Arc::new(BTreeMap::from([(SettingKey::Ui("now-playing".into()), saved)])),
        ..SettingsSlice::default()
    });
    let (_, view) = open(cx, engine, true, |_| {});
    assert!(
        !present(view, "now-playing-title"),
        "a hidden element stays hidden after a restart"
    );
    assert!(
        !labelled(&tree_nodes(view), "Morning Rain"),
        "and is not read out either"
    );
}

#[test]
fn nerd_line() {
    let sample = Facts {
        format: Some(flac()),
        output_rate_hz: Some(96_000),
        local: Some(true),
        transcoded: false,
        buffer_ms: None,
    };
    assert_eq!(
        nerds::line(&sample),
        "FLAC / 24 bit / 96 kHz / 2\u{2009}914 kbps / Local"
    );

    let resampled = Facts {
        format: Some(flac()),
        output_rate_hz: Some(48_000),
        local: Some(true),
        transcoded: false,
        buffer_ms: None,
    };
    assert_eq!(
        nerds::line(&resampled),
        "FLAC / 24 bit / 96 kHz / 2\u{2009}914 kbps / Local / Resampled to 48 kHz"
    );

    let sparse = Facts {
        format: format(Codec::Mp3, None, None, Some(320)),
        ..Facts::default()
    };
    assert_eq!(nerds::line(&sparse), "MP3 / 320 kbps");

    let zeros = Facts {
        format: format(Codec::Opus, Some(0), Some(0), Some(0)),
        output_rate_hz: Some(0),
        local: None,
        transcoded: false,
        buffer_ms: Some(0),
    };
    assert_eq!(
        nerds::line(&zeros),
        "Opus",
        "unknown values are left out, not shown as 0"
    );

    let transcoded = Facts {
        format: format(Codec::Opus, None, Some(48_000), Some(160)),
        output_rate_hz: Some(48_000),
        local: Some(false),
        transcoded: true,
        buffer_ms: None,
    };
    assert_eq!(
        nerds::line(&transcoded),
        "Opus / 48 kHz / 160 kbps / Stream / Transcoded"
    );

    let alac = Facts {
        format: format(Codec::Alac, Some(16), Some(44_100), Some(1000)),
        ..Facts::default()
    };
    assert_eq!(nerds::line(&alac), "ALAC / 16 bit / 44.1 kHz / 1\u{2009}000 kbps");

    let unknown_rate = Facts {
        format: format(Codec::Wav, Some(16), None, None),
        output_rate_hz: Some(44_100),
        local: Some(true),
        transcoded: false,
        buffer_ms: None,
    };
    assert_eq!(nerds::line(&unknown_rate), "WAV / 16 bit / Local / Output 44.1 kHz");

    let matching_rate = Facts {
        format: format(Codec::Aac, None, Some(44_100), Some(256)),
        output_rate_hz: Some(44_100),
        local: Some(false),
        transcoded: false,
        buffer_ms: None,
    };
    assert_eq!(
        nerds::line(&matching_rate),
        "AAC / 44.1 kHz / 256 kbps / Stream",
        "the output rate is only named when it differs"
    );

    let buffered = Facts {
        format: format(Codec::Flac, Some(16), Some(44_100), Some(900)),
        output_rate_hz: Some(44_100),
        local: Some(true),
        transcoded: false,
        buffer_ms: Some(2_500),
    };
    assert_eq!(
        nerds::line(&buffered),
        "FLAC / 16 bit / 44.1 kHz / 900 kbps / Local / Buffer 2.5 s"
    );

    assert_eq!(nerds::line(&Facts::default()), "");

    let track = covered_track("Morning Rain");
    let mut online = track.clone();
    online.versions[0].availability = Availability::Online;
    let mut playback = slice_with(Some(track));
    let output = playback.output.take().expect("there is an output");
    playback.output = Some(OutputDevice {
        sample_rate_hz: Some(48_000),
        ..output
    });
    playback.transcoded = true;
    playback.buffered = vec![Span {
        start_ms: 0,
        end_ms: 72_000,
    }];
    let gathered = Facts::of(&playback, &online, 62_000);
    assert_eq!(
        nerds::line(&gathered),
        "FLAC / 24 bit / 96 kHz / 2\u{2009}914 kbps / Stream / Transcoded / Resampled to 48 kHz / Buffer 10 s"
    );
}

#[gpui_kit::test]
fn bookmarks_show_on_the_seek_bar(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    prepare(&engine);
    engine.answer(
        Query::Bookmarks {
            track: Some(TrackId(7)),
        },
        QueryResult::Bookmarks(vec![
            Bookmark {
                id: BookmarkId(1),
                track: TrackId(7),
                start_ms: 60_000,
                end_ms: None,
                label: "1:00".into(),
                note: String::new(),
                created_at: 0,
            },
            Bookmark {
                id: BookmarkId(2),
                track: TrackId(7),
                start_ms: 180_000,
                end_ms: Some(200_000),
                label: "3:00".into(),
                note: "Chorus".into(),
                created_at: 0,
            },
        ]),
    );
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    assert!(present(view, ("now-playing-bookmark", 0usize)));
    assert!(present(view, ("now-playing-bookmark", 1usize)));
    let bar = bounds_of(view, "now-playing-track");
    for (index, share) in [(0usize, 0.25_f32), (1, 0.75)] {
        let mark = bounds_of(view, ("now-playing-bookmark", index));
        let at = f32::from(mark.origin.x - bar.origin.x) / f32::from(bar.size.width);
        assert!((at - share).abs() < 0.02, "mark {index} sits at {at}, not {share}");
    }

    view.simulate_keystrokes("b");
    frame(view);
    let last = engine.intents().last().cloned().expect("B adds a bookmark");
    assert_eq!(
        last,
        Intent::Library(LibraryIntent::AddBookmark {
            track: TrackId(7),
            start_ms: 62_000,
            end_ms: None,
            label: "1:02".into(),
            note: String::new(),
        })
    );

    engine.answer(
        Query::Bookmarks {
            track: Some(TrackId(7)),
        },
        QueryResult::Bookmarks(vec![Bookmark {
            id: BookmarkId(3),
            track: TrackId(7),
            start_ms: 62_000,
            end_ms: None,
            label: "1:02".into(),
            note: String::new(),
            created_at: 0,
        }]),
    );
    engine.set_library(au_contracts::engine::LibrarySlice {
        revision: 1,
        ..Default::default()
    });
    frame(view);
    frame(view);
    assert!(present(view, ("now-playing-bookmark", 0usize)));
    assert!(!present(view, ("now-playing-bookmark", 1usize)));

    let mut second = covered_track("Second Song");
    second.id = TrackId(8);
    engine.answer(
        Query::Bookmarks {
            track: Some(TrackId(8)),
        },
        QueryResult::Bookmarks(Vec::new()),
    );
    engine.set_playback(slice_with(Some(second)));
    frame(view);
    frame(view);
    assert!(!present(view, ("now-playing-bookmark", 0usize)));
}

fn waveform_requests(engine: &FakeEngine) -> Vec<TrackId> {
    engine
        .asked()
        .into_iter()
        .filter_map(|query| match query {
            Query::Waveform { track } => Some(track),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
fn waveform_is_loaded_once_per_song(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    let mut playback = slice_with(Some(covered_track("Morning Rain")));
    playback.status = PlayStatus::Loading;
    engine.set_playback(playback.clone());
    engine.answer(
        Query::Waveform { track: TrackId(7) },
        QueryResult::Waveform(vec![120; 400]),
    );
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    let height = bounds_of(view, "now-playing-track").size.height;
    assert_eq!(height, px(44.0));
    playback.status = PlayStatus::Paused;
    engine.set_playback(playback.clone());
    frame(view);
    frame(view);
    assert!(present(view, "au-seek-waveform"));
    assert_eq!(bounds_of(view, "now-playing-track").size.height, height);
    let nodes = tree_nodes(view);
    let slider = nodes
        .iter()
        .find(|node| node["aria"]["role"] == "Slider" && node["aria"]["label"] == "Seek")
        .expect("the waveform is a slider");
    assert_eq!(slider["aria"]["numeric_value"].as_f64(), Some(62_000.0));
    playback.position_ms += 1_000;
    engine.set_playback(playback);
    frame(view);
    assert_eq!(waveform_requests(&engine), [TrackId(7)]);

    let mut next = covered_track("Second Song");
    next.id = TrackId(8);
    engine.answer(Query::Waveform { track: next.id }, QueryResult::Waveform(Vec::new()));
    engine.set_playback(slice_with(Some(next)));
    frame(view);
    frame(view);
    assert_eq!(waveform_requests(&engine), [TrackId(7), TrackId(8)]);
    assert!(!present(view, "au-seek-waveform"));
    assert_eq!(bounds_of(view, "now-playing-track").size.height, height);
    assert!(
        tree_nodes(view)
            .iter()
            .any(|node| node["aria"]["role"] == "Slider" && node["aria"]["label"] == "Seek")
    );
}

#[gpui_kit::test]
fn measured_peaks_are_visible_on_the_first_frame(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    let mut samples = vec![60; 400];
    samples[200..].fill(245);
    engine.answer(Query::Waveform { track: TrackId(7) }, QueryResult::Waveform(samples));
    let (_, view) = open(cx, engine, false, |_| {});
    let bar = bounds_of(view, "au-seek-waveform");
    // Check the drawn contour, not just the presence of a slider. The animation clock has not advanced.
    let (quiet, loud) = view.update(|window, _| {
        let scale = window.scale_factor();
        let mut quiet = 0;
        let mut loud = 0;
        for quad in window.painted_quads() {
            let x = px(quad.bounds.origin.x.0 / scale);
            let y = px(quad.bounds.origin.y.0 / scale);
            let height = quad.bounds.size.height.0 / scale;
            if (quad.bounds.size.width.0 / scale - 3.0).abs() > 0.5
                || x < bar.left()
                || x > bar.right()
                || y < bar.top() - px(1.0)
                || y > bar.bottom()
            {
                continue;
            }
            if x < bar.center().x && height < 12.0 {
                quiet += 1;
            }
            if x > bar.center().x && height > 20.0 {
                loud += 1;
            }
        }
        (quiet, loud)
    });
    assert!(
        quiet > 10 && loud > 10,
        "expected short and tall bars, got {quiet} and {loud}"
    );
}

#[gpui_kit::test]
fn waveform_recovers_when_the_same_song_becomes_local(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    let mut track = covered_track("Morning Rain");
    track.versions[0].availability = Availability::Online;
    let query = Query::Waveform { track: track.id };
    engine.answer(query.clone(), QueryResult::Waveform(Vec::new()));
    engine.set_playback(slice_with(Some(track.clone())));
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    frame(view);
    assert!(!present(view, "au-seek-waveform"));
    assert_eq!(waveform_requests(&engine), [track.id]);

    engine.answer(query, QueryResult::Waveform(vec![135; 400]));
    track.versions[0].availability = Availability::Downloaded;
    engine.set_playback(slice_with(Some(track.clone())));
    frame(view);
    frame(view);
    assert!(present(view, "au-seek-waveform"));
    let mut replay = slice_with(Some(track.clone()));
    replay.play += 1;
    engine.set_playback(replay);
    frame(view);
    assert_eq!(waveform_requests(&engine), [track.id, track.id]);
}

#[gpui_kit::test]
fn missing_waveform_retries_on_full_buffer_and_completed_analysis(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    let mut track = covered_track("Morning Rain");
    track.versions[0].availability = Availability::Online;
    let id = track.id;
    let query = Query::Waveform { track: id };
    engine.answer(query.clone(), QueryResult::Waveform(Vec::new()));
    let mut playback = slice_with(Some(track));
    engine.set_playback(playback.clone());
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    frame(view);
    playback.buffered = vec![Span {
        start_ms: 0,
        end_ms: playback.duration_ms / 2,
    }];
    engine.set_playback(playback.clone());
    frame(view);
    assert_eq!(waveform_requests(&engine), [id]);
    playback.buffered[0].end_ms = playback.duration_ms;
    engine.set_playback(playback);
    frame(view);
    frame(view);
    assert_eq!(waveform_requests(&engine), [id; 2]);
    assert!(!present(view, "au-seek-waveform"));

    engine.answer(query, QueryResult::Waveform(vec![135; 400]));
    engine.set_library(au_contracts::engine::LibrarySlice {
        revision: 1,
        analysed: 1,
        ..Default::default()
    });
    frame(view);
    frame(view);
    assert!(present(view, "au-seek-waveform"));
    assert_eq!(waveform_requests(&engine), [id; 3]);
}

#[gpui_kit::test]
fn waveform_failure_retries_on_replay_but_not_position_updates(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    let mut playback = slice_with(Some(covered_track("Morning Rain")));
    let query = Query::Waveform { track: TrackId(7) };
    engine.refuse(query.clone(), CoreError::new(ErrorCode::Timeout, "waveform"));
    engine.set_playback(playback.clone());
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    frame(view);
    playback.position_ms += 1_000;
    engine.set_playback(playback.clone());
    frame(view);
    assert_eq!(waveform_requests(&engine), [TrackId(7)]);
    engine.answer(query, QueryResult::Waveform(vec![90; 400]));
    playback.play += 1;
    engine.set_playback(playback);
    frame(view);
    frame(view);
    assert!(present(view, "au-seek-waveform"));
    assert_eq!(waveform_requests(&engine), [TrackId(7); 2]);
}

#[gpui_kit::test]
fn only_a_visible_waveform_asks_for_samples(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    engine.answer(
        Query::Waveform { track: TrackId(7) },
        QueryResult::Waveform(vec![180; 400]),
    );
    with_settings(&engine, serde_json::json!({ "seekLook": "line" }));
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    assert!(waveform_requests(&engine).is_empty());
    with_settings(&engine, serde_json::json!({ "hidden": ["seek"] }));
    frame(view);
    frame(view);
    assert!(!present(view, "now-playing-track"));
    assert!(waveform_requests(&engine).is_empty());

    for count in 1..=2 {
        with_settings(&engine, serde_json::json!({ "seekLook": "waveform" }));
        frame(view);
        frame(view);
        assert!(present(view, "au-seek-waveform"));
        assert_eq!(waveform_requests(&engine).len(), count);
        with_settings(&engine, serde_json::json!({ "seekLook": "wave" }));
        frame(view);
        frame(view);
        assert!(present(view, "au-seek-wave"));
        assert_eq!(waveform_requests(&engine).len(), count);
    }
}

fn more(view: &mut VisualTestContext) -> Vec<Value> {
    view.update(|window, cx| window.click("now-playing-more", cx));
    frame(view);
    frame(view);
    tree_nodes(view).into_iter().map(|node| node["aria"].clone()).collect()
}

fn open_customise(view: &mut VisualTestContext) {
    support::choose_more(view, "Customise");
}

#[gpui_kit::test]
fn audio_information_exposes_each_row_to_accessibility(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    let (_, view) = open(cx, engine, true, |_| {});
    support::choose_more(view, "Audio information");
    view.update(|window, cx| window.click("audio-info-toggle", cx));
    let dialog = tree_nodes(view);
    for name in [
        "Decoder",
        "FLAC",
        "24 bit · 96 kHz · 2\u{2009}914 kbps · Stereo",
        "Source",
        "Local",
        "Sound settings",
        "Loudness leveling",
        "Automatic gain",
        "Equalizer",
        "Volume",
        "80%",
        "Target gain",
        "-5.8 dB",
        "Output",
        "Speakers",
        "Device rate",
        "96 kHz",
    ] {
        assert!(labelled(&dialog, name), "missing audio information row {name}");
    }
    for missing in ["32-bit float", "Limiter gain", "Rubato FFT", "Changed by Aurestia"] {
        assert!(!labelled(&dialog, missing), "no live {missing} while paused");
    }
}

struct MusicTap;

impl PcmTap for MusicTap {
    fn output_stream(&self) -> Option<au_contracts::audio::OutputStreamInfo> {
        Some(au_contracts::audio::OutputStreamInfo {
            device_key: "speakers".to_owned(),
            api: "WASAPI",
            sample_rate_hz: 48_000,
            channels: 2,
            sample_bits: 32,
            floating_point: true,
            callback_frames: 480,
        })
    }

    fn latest(&self, _: &mut [f32]) -> TapInfo {
        TapInfo {
            sample_rate_hz: 48_000,
            written: 0,
            playing: true,
        }
    }

    fn levels(&self) -> Option<(f32, f32)> {
        Some((0.5, 0.25))
    }
}

#[gpui_kit::test]
fn audio_information_follows_playback_without_advanced_stats(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    let mut track = covered_track("Morning Rain");
    track.versions[0].gain.track_db = Some(-7.0);
    let mut playback = slice_with(Some(track));
    playback.status = PlayStatus::Playing;
    let endpoint = playback.output.as_mut().expect("speakers");
    endpoint.sample_rate_hz = Some(48_000);
    // A locally opened AirPlay endpoint may have a Cast kind from its name.
    endpoint.kind = OutputKind::Cast;
    endpoint.name = "AirPlay".into();
    playback.buffered.push(Span {
        start_ms: 60_000,
        end_ms: 64_500,
    });
    let mut eq = EqCurve::flat();
    eq.bands[0].gain_db = 3.;
    eq.bands[1].gain_db = -3.;
    eq.bands[1].on = false;
    playback.dsp.eq = Some(eq);
    playback.dsp.mono = true;
    engine.set_tap(Some(Arc::new(MusicTap)));
    engine.set_playback(playback.clone());
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    assert!(!present(view, "now-playing-nerds"));
    view.update(|window, cx| window.click("now-playing-audio-info", cx));
    let overview = tree_nodes(view);
    assert!(labelled(&overview, "96 → 48 kHz"));
    assert!(labelled(&overview, "10.0 ms"));
    for id in [
        "now-playing-cover",
        "now-playing-shuffle-slot",
        "now-playing-repeat-slot",
        "now-playing-volume",
        "now-playing-lyrics-toggle",
    ] {
        assert!(present(view, id), "missing {id} while the popover is open");
    }
    view.update(|window, cx| window.click("audio-info-toggle", cx));
    let live = tree_nodes(view);
    assert!(present(view, "audio-inspector"));
    assert!(present(view, "now-playing-play-slot"));
    assert!(!view.update(|window, cx| window.has_active_dialog(cx)));
    for value in [
        "Buffered ahead",
        "2.5 s",
        "96 kHz → 48 kHz",
        "Rubato FFT",
        "Processing",
        "32-bit float",
        "Track tag",
        "-7.0 dB",
        "ReplayGain",
        "-6.0 dB",
        "Limiter gain",
        "-12.0 dB",
        "One adjusted band",
        "Mono mix",
        "Changed by Aurestia",
        "WASAPI",
        "32-bit float · 48 kHz · Stereo",
        "480 frames · 10.0 ms",
        "Resampler · ReplayGain · Equalizer · Channel mix · Limiter · Volume",
    ] {
        assert!(labelled(&live, value), "missing {value}");
    }

    playback.play += 1;
    playback.format = format(Codec::Opus, None, Some(48_000), Some(160));
    playback.transcoded = true;
    playback.dsp.muted = true;
    playback.dsp.eq = Some(EqCurve::flat());
    playback.buffered.clear();
    engine.set_playback(playback);
    let next = tree_nodes(view);
    for value in ["Opus", "Original sample rate", "Muted", "−∞ dB", "Flat"] {
        assert!(labelled(&next, value), "missing {value}");
    }
    for stale in ["FLAC", "Rubato FFT", "Track tag", "Buffered ahead", "One adjusted band"] {
        assert!(!labelled(&next, stale), "stale {stale}");
    }
    view.simulate_resize(Size {
        width: px(360.),
        height: px(400.),
    });
    frame(view);
    frame(view);
    let panel = bounds_of(view, "audio-inspector");
    assert!(panel.left() >= px(0.) && panel.right() <= px(360.));
    assert!(panel.top() >= px(0.) && panel.bottom() <= px(400.));
    assert!(present(view, "now-playing-play-slot"));
    for id in [
        "audio-info-close",
        "now-playing-play-slot",
        "now-playing-volume",
        "now-playing-more",
    ] {
        let bounds = bounds_of(view, id);
        assert!(
            bounds.left() >= px(0.)
                && bounds.right() <= px(360.)
                && bounds.top() >= px(0.)
                && bounds.bottom() <= px(400.),
            "{id} is outside the compact player: {bounds:?}"
        );
    }
    let play = bounds_of(view, "now-playing-play-slot");
    assert!(panel.bottom() < play.top());
    let path = bounds_of(view, "audio-info-path");
    assert!(path.left() >= px(0.) && path.right() <= px(360.));
    assert!(path.size.height > px(400.), "the panel must let its body scroll");
    view.simulate_keystrokes("escape");
    frame(view);
    assert!(!present(view, "audio-inspector"));
    assert_eq!(bounds_of(view, "now-playing-play-slot"), play);
    view.update(|window, cx| window.click("now-playing-audio-info", cx));
    assert!(present(view, "audio-inspector"));
    view.update(|window, cx| window.click("audio-info-close", cx));
    assert!(!present(view, "audio-inspector"));
    assert!(!view.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn format_popover_preserves_layout_and_closes_on_outside_click(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    let requests = waveform_requests(&engine).len();
    let ids = ["now-playing-cover", "now-playing-track", "now-playing-play-slot"];
    let before = ids.map(|id| bounds_of(view, id));
    view.update(|window, cx| window.click("now-playing-audio-info", cx));
    frame(view);
    assert!(present(view, "audio-inspector"));
    assert_eq!(before, ids.map(|id| bounds_of(view, id)));
    assert_eq!(requests, waveform_requests(&engine).len());
    view.update(|window, cx| window.click("now-playing-lyrics-toggle", cx));
    frame(view);
    assert!(!present(view, "audio-inspector"));
}

#[gpui_kit::test]
fn audio_information_does_not_impute_local_processing_to_cast(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    let mut playback = slice_with(Some(covered_track("Morning Rain")));
    playback.status = PlayStatus::Playing;
    playback.format = None;
    playback.transcoded = true;
    let device = playback.output.as_mut().expect("output");
    device.kind = OutputKind::Cast;
    device.key = "cast:living-room".into();
    device.name = "Living room".into();
    device.sample_rate_hz = None;
    engine.set_tap(Some(Arc::new(MusicTap)));
    engine.set_playback(playback);
    let (_, view) = open(cx, engine, true, |_| {});
    view.update(|window, cx| window.click("now-playing-audio-info", cx));
    view.update(|window, cx| window.click("audio-info-toggle", cx));
    let nodes = tree_nodes(view);
    for name in ["Not reported", "Cast", "Living room"] {
        assert!(labelled(&nodes, name), "missing {name}");
    }
    for name in [
        "FLAC",
        "Processing",
        "Device rate",
        "Limiter gain",
        "Resampler",
        "Target gain",
    ] {
        assert!(!labelled(&nodes, name), "unexpected {name}");
    }
}

#[gpui_kit::test]
fn customise_can_retry_an_unavailable_waveform_without_changing_settings(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    open_customise(view);
    assert!(present(view, "customise-retry"));
    engine.answer(
        Query::Waveform { track: TrackId(7) },
        QueryResult::Waveform(vec![100; 400]),
    );
    let before = engine.intents().len();
    view.update(|window, cx| window.click("customise-retry", cx));
    frame(view);
    frame(view);
    assert!(!present(view, "customise-retry"));
    assert!(present(view, "au-seek-waveform"));
    assert_eq!(waveform_requests(&engine), [TrackId(7); 2]);
    assert_eq!(engine.intents().len(), before);
}

#[gpui_kit::test]
fn slow_stream_shows_measured_download_progress(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    let mut playback = slice_with(Some(covered_track("Morning Rain")));
    playback.status = PlayStatus::Buffering;
    playback.download_percent = Some(47);
    engine.set_playback(playback.clone());
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    assert!(present(view, "now-playing-download"));
    playback.download_percent = None;
    playback.status = PlayStatus::Playing;
    engine.set_playback(playback);
    frame(view);
    assert!(!present(view, "now-playing-download"));
}

#[gpui_kit::test]
fn customise_saves_both_utility_switches_and_artwork_choices(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    open_customise(view);
    for id in ["customise-cover-size", "customise-background"] {
        view.update(|window, cx| window.within(id).click(1usize, cx));
        frame(view);
    }
    for id in [
        "customise-stack-slot",
        "customise-quality-slot",
        "customise-visualiser-slot",
    ] {
        view.update(|window, cx| window.click(id, cx));
        frame(view);
    }
    let Some(Intent::Settings(SettingsIntent::Set { value, .. })) = engine.intents().pop() else {
        panic!("expected player settings");
    };
    assert_eq!(value["stacked"], true);
    assert_eq!(value["coverSmall"], true);
    assert_eq!(value["background"], "plain");
    assert_eq!(value["showQuality"], true);
    assert_eq!(value["showVisualiser"], false);
    assert!(present(view, "now-playing-nerds"));
    assert!(!present(view, "now-playing-visualiser"));
}

#[gpui_kit::test]
fn customise_reflows_choices_and_keeps_done_on_screen(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    let (_, view) = open(cx, engine, true, |_| {});
    open_customise(view);
    let cover = bounds_of(view, "customise-cover-size");
    let background = bounds_of(view, "customise-background");
    assert!(cover.right() <= background.left());
    assert!(cover.size.height >= px(60.0));
    view.simulate_resize(Size {
        width: px(360.0),
        height: px(480.0),
    });
    frame(view);
    frame(view);
    let cover = bounds_of(view, "customise-cover-size");
    let background = bounds_of(view, "customise-background");
    assert!(cover.bottom() <= background.top());
    let choices = bounds_of(view, "customise-seek-look");
    assert!(choices.left() >= px(0.0) && choices.right() <= px(360.0));
    let done = bounds_of(view, "customise-done-slot");
    assert!(done.top() > choices.bottom() && done.bottom() <= px(480.0));
    view.update(|window, cx| window.click("customise-done-slot", cx));
    frame(view);
    assert!(!view.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn customise_remembers_the_seek_look(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    let saved = {
        let (_, view) = open(cx, engine.clone(), true, |_| {});
        open_customise(view);
        view.update(|window, cx| window.within("customise-seek-look").click(1usize, cx));
        frame(view);
        assert!(present(view, "au-seek-wave"));
        let Some(Intent::Settings(SettingsIntent::Set { key, value })) = engine.intents().pop() else {
            panic!("expected the seek look to be saved");
        };
        assert_eq!(key, SettingKey::Ui("now-playing".into()));
        assert_eq!(value["seekLook"], "wave");
        value
    };
    with_settings(&engine, saved);
    let (_, view) = open(cx, engine, true, |_| {});
    assert!(present(view, "au-seek-wave"));
}

// Keep the first answer pending while the next song loads.
struct SlowWaveform {
    inner: Arc<FakeEngine>,
    pending: Mutex<Option<oneshot::Receiver<()>>>,
}

impl EngineApi for SlowWaveform {
    fn query(&self, query: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        let slow = matches!(query, Query::Waveform { track: TrackId(7) });
        let answer = self.inner.query(query);
        if slow {
            let wait = self
                .pending
                .lock()
                .expect("pending waveform")
                .take()
                .expect("one request");
            Box::pin(async move {
                let _ = wait.await;
                answer.await
            })
        } else {
            answer
        }
    }

    fn dispatch(&self, intent: Intent) {
        self.inner.dispatch(intent);
    }
    fn slices(&self) -> &Slices {
        self.inner.slices()
    }
    fn next_seek_sequence(&self) -> u64 {
        self.inner.next_seek_sequence()
    }
    fn frame(&self, instance: &str) -> watch::Receiver<Arc<WidgetFrame>> {
        self.inner.frame(instance)
    }
    fn next_notice(&self) -> BoxFut<'static, Notice> {
        self.inner.next_notice()
    }
    fn next_request(&self) -> BoxFut<'static, UiRequest> {
        self.inner.next_request()
    }
    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        self.inner.tap()
    }
    fn mono_ms(&self) -> u64 {
        self.inner.mono_ms()
    }
}

#[gpui_kit::test]
fn late_waveform_does_not_replace_the_new_song(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare(&engine);
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    engine.answer(
        Query::Waveform { track: TrackId(7) },
        QueryResult::Waveform(vec![255; 400]),
    );
    let (finish, wait) = oneshot::channel();
    let slow = Arc::new(SlowWaveform {
        inner: engine.clone(),
        pending: Mutex::new(Some(wait)),
    });
    let (_, view) = open(cx, slow, true, |_| {});
    assert_eq!(waveform_requests(&engine), [TrackId(7)]);
    assert!(!present(view, "au-seek-waveform"));
    let mut next = covered_track("Second Song");
    next.id = TrackId(8);
    engine.answer(Query::Waveform { track: next.id }, QueryResult::Waveform(Vec::new()));
    engine.set_playback(slice_with(Some(next)));
    frame(view);
    frame(view);
    assert_eq!(waveform_requests(&engine), [TrackId(7), TrackId(8)]);
    let _ = finish.send(());
    frame(view);
    frame(view);
    assert!(!present(view, "au-seek-waveform"));
}

#[gpui_kit::test]
fn mixed_direction_title_wraps_clear_of_like_on_a_phone(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let title = "\u{627}\u{62e}\u{62a}\u{628}\u{627}\u{631} Sample 123 Sample 456 Sample 789";
    engine.set_playback(slice_with(Some(covered_track(title))));
    prepare(&engine);
    let (_, view) = open(cx, engine, true, |_| {});
    view.simulate_resize(Size {
        width: px(360.0),
        height: px(640.0),
    });
    frame(view);
    frame(view);
    let heading = bounds_of(view, "now-playing-title");
    let like = bounds_of(view, "now-playing-like-slot");
    assert!(heading.size.height > px(33.0) && heading.size.height <= px(66.0));
    assert!(heading.right() <= like.left() && like.right() <= px(360.0));
    assert!(!present(view, "now-playing-title-marquee"));
    assert!(labelled(&tree_nodes(view), title));
}

#[gpui_kit::test]
fn long_titles_scroll(cx: &mut TestAppContext) {
    let long = "A Very Long Song Title That Will Not Fit Inside The Column Of The Now Playing Page, Not Even Close";
    {
        let engine = FakeEngine::new();
        let mut playing = slice_with(Some(covered_track("Morning Rain")));
        playing.status = PlayStatus::Playing;
        engine.set_playback(playing);
        prepare(&engine);
        let (_, view) = open(cx, engine, false, |_| {});
        assert!(!present(view, "now-playing-title-marquee"));
        assert!(labelled(&tree_nodes(view), "Morning Rain"));
    }
    {
        let engine = FakeEngine::new();
        let mut playing = slice_with(Some(covered_track(long)));
        playing.status = PlayStatus::Playing;
        engine.set_playback(playing);
        prepare(&engine);
        let (_, view) = open(cx, engine, false, |_| {});
        assert!(present(view, "now-playing-title-marquee"));
        assert!(labelled(&tree_nodes(view), long));
    }
    {
        let engine = FakeEngine::new();
        let mut playing = slice_with(Some(covered_track(long)));
        playing.status = PlayStatus::Playing;
        engine.set_playback(playing);
        prepare(&engine);
        let (_, view) = open(cx, engine, true, |_| {});
        assert!(!present(view, "now-playing-title-marquee"));
        assert!(labelled(&tree_nodes(view), long));
    }
}

struct TypingPage {
    input: Entity<InputState>,
}

impl Render for TypingPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p_4().child(field(&self.input, "Find"))
    }
}

fn typing_page(_: Route, _: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let input = field_state("Find", window, cx);
    cx.new(|_| TypingPage { input }).into()
}

struct SlotPage {
    heading: &'static str,
}

impl Render for SlotPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p_4().child(text!(self.heading))
    }
}

fn slot_page(route: Route, _: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    let heading = match route.kind {
        RouteKind::Lyrics => "Lyrics slot",
        RouteKind::Queue => "Queue slot",
        _ => "Panel slot",
    };
    cx.new(|_| SlotPage { heading }).into()
}

#[gpui_kit::test]
fn closing_lyrics_releases_practice_keys(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(slice_with(Some(covered_track("Quiet hours"))));
    prepare(&engine);
    with_settings(&engine, serde_json::json!({ "panel": "lyrics" }));
    let (_, view) = open(cx, engine.clone(), true, au_ui_player::lyrics::register);
    view.update(|window, cx| window.click("lyrics-practice", cx));
    frame(view);
    assert!(present(view, "practice-bar"));
    view.simulate_keystrokes("escape");
    frame(view);
    assert!(!present(view, "practice-bar"));
    let before = engine.intents().len();
    view.simulate_keystrokes("[ ] - =");
    frame(view);
    assert_eq!(engine.intents().len(), before);
}

#[gpui_kit::test]
fn shortcuts_wait_while_typing(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    prepare(&engine);
    with_settings(&engine, serde_json::json!({ "panel": "lyrics" }));
    let (_, view) = open(cx, engine.clone(), true, |reg| {
        reg.view(RouteKind::Lyrics, typing_page);
    });
    let mut focused = false;
    for _ in 0..32 {
        view.update(|window, cx| window.focus_next(cx));
        frame(view);
        let shown = tree(view);
        let Some(active) = shown["gpui_focus"].as_str() else {
            continue;
        };
        let is_input = shown["nodes"]
            .as_object()
            .and_then(|all| all.get(active))
            .is_some_and(|node| node["aria"]["role"].as_str() == Some("TextInput"));
        if is_input {
            focused = true;
            break;
        }
    }
    assert!(focused, "a text field can be focused");
    let before = engine.intents().len();
    view.simulate_keystrokes("l");
    frame(view);
    view.simulate_keystrokes("q");
    frame(view);
    view.simulate_keystrokes("b");
    frame(view);
    assert_eq!(engine.intents().len(), before);
    assert!(present(view, "now-playing-lyrics"));
}

#[gpui_kit::test]
fn empty_state_when_nothing_plays(cx: &mut TestAppContext) {
    for panel in ["none", "lyrics", "queue"] {
        let engine = FakeEngine::new();
        with_settings(&engine, serde_json::json!({ "panel": panel }));
        let (ui, view) = open(cx, engine, true, |_| {});
        assert!(present(view, "now-playing-empty"), "{panel} shows the empty state");
        let shown = tree_nodes(view);
        assert!(labelled(&shown, "Nothing playing"));
        assert!(labelled(
            &shown,
            "Choose something from your library to start the music."
        ));
        assert!(!labelled(&shown, "0:00"));
        assert!(shown.iter().all(|node| node["aria"]["role"].as_str() != Some("Slider")));
        assert!(button(&shown, "Open library").is_some());
        if panel == "none" {
            view.update(|window, cx| window.click("now-playing-library", cx));
            frame(view);
            let current = view.update(|_, cx| ui.nav.current(cx));
            assert_eq!(current.kind, RouteKind::Tracks);
        }
    }
}

#[gpui_kit::test]
fn slots_fill_from_the_registry(cx: &mut TestAppContext) {
    for (panel, kind, heading) in [
        ("lyrics", RouteKind::Lyrics, "Lyrics slot"),
        ("queue", RouteKind::Queue, "Queue slot"),
    ] {
        {
            let engine = FakeEngine::new();
            engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
            prepare(&engine);
            with_settings(&engine, serde_json::json!({ "panel": panel }));
            let (_, view) = open(cx, engine, true, |_| {});
            let shown = tree_nodes(view);
            assert!(!labelled(&shown, "Not here yet"));
            assert!(present(view, format!("now-playing-{panel}")));
        }
        {
            let engine = FakeEngine::new();
            engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
            prepare(&engine);
            with_settings(&engine, serde_json::json!({ "panel": panel }));
            let (_, view) = open(cx, engine, true, move |reg| {
                reg.view(kind, slot_page);
            });
            assert!(labelled(&tree_nodes(view), heading));
        }
    }
}

fn render_picture(
    panel: &'static str,
    status: Option<PlayStatus>,
    mut slice: ThemeSlice,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let engine = FakeEngine::new();
    if let Some(status) = status {
        let mut playback = slice_with(Some(covered_track("Morning Rain")));
        playback.status = status;
        engine.set_playback(playback);
        prepare(&engine);
    } else {
        slice.backdrop = None;
    }
    with_settings(&engine, serde_json::json!({ "panel": panel }));
    set_theme(&slice, cx);
    if status.is_some() {
        backdrop::set_image(CoverId(41), cover_image(), cx);
    }
    let ui = UiCx {
        engine,
        nav: Nav::new(route(RouteKind::Player), cx),
    };
    ui.share(cx);
    let mut reg = Registry::default();
    au_ui_player::now_playing::register(&mut reg);
    reg.view(RouteKind::Queue, slot_page);
    reg.view(RouteKind::Lyrics, slot_page);
    au_ui_player::visualizer::register(&mut reg);
    reg.install(cx);
    Registry::open(route(RouteKind::Player), &ui, window, cx)
}

const PHONE: Size<Pixels> = Size {
    width: px(420.0),
    height: px(800.0),
};

#[test]
fn embedded_visualizer_in_player() {
    shot(
        "now_playing/visualizer-panel",
        DESKTOP,
        ThemeMode::Dark,
        |window, cx| {
            render_picture(
                "visualizer",
                Some(PlayStatus::Paused),
                album_theme(ThemeMode::Dark, true),
                window,
                cx,
            )
        },
    );
}

#[test]
fn audio_info_after_clicking_the_format() {
    for (name, size) in [
        (
            "now_playing/audio-info-details",
            Size {
                width: px(1160.),
                height: px(740.),
            },
        ),
        (
            "now_playing/audio-info",
            Size {
                width: px(1160.),
                height: px(900.),
            },
        ),
        (
            "now_playing/audio-info-compact",
            Size {
                width: px(360.),
                height: px(540.),
            },
        ),
    ] {
        au_ui_kit::testing::shot_after(
            name,
            size,
            ThemeMode::Dark,
            |window, cx| {
                let engine = FakeEngine::new();
                prepare(&engine);
                let mut playing = slice_with(Some(covered_track("Morning Rain")));
                playing.status = PlayStatus::Playing;
                playing.output.as_mut().expect("local device").sample_rate_hz = Some(48_000);
                engine.set_playback(playing);
                engine.set_tap(Some(Arc::new(MusicTap)));
                let shape = (0..400)
                    .map(|i| {
                        let x = i as f32;
                        (28. + (x * 0.17).sin().abs() * 105. + (x * 0.94).cos().abs() * 108.) as u8
                    })
                    .collect();
                engine.answer(Query::Waveform { track: TrackId(7) }, QueryResult::Waveform(shape));
                set_theme(&album_theme(ThemeMode::Dark, true), cx);
                backdrop::set_image(CoverId(41), cover_image(), cx);
                let ui = UiCx {
                    engine,
                    nav: Nav::new(route(RouteKind::Player), cx),
                };
                ui.share(cx);
                let mut registry = Registry::default();
                au_ui_player::now_playing::register(&mut registry);
                registry.install(cx);
                Registry::open(route(RouteKind::Player), &ui, window, cx)
            },
            |window, cx| {
                window.click("now-playing-audio-info", cx);
                if name.ends_with("-details") {
                    window.click("audio-info-toggle", cx);
                }
            },
        );
    }
}

#[test]
fn pictures_of_the_calm_player() {
    let cases = [
        (
            "paused-album-dark",
            DESKTOP,
            ThemeMode::Dark,
            "none",
            Some(PlayStatus::Paused),
            true,
        ),
        (
            "playing-album-dark",
            DESKTOP,
            ThemeMode::Dark,
            "none",
            Some(PlayStatus::Playing),
            true,
        ),
        (
            "loading-album-dark",
            DESKTOP,
            ThemeMode::Dark,
            "none",
            Some(PlayStatus::Loading),
            true,
        ),
        ("empty-dark", DESKTOP, ThemeMode::Dark, "none", None, true),
        (
            "paused-album-light",
            DESKTOP,
            ThemeMode::Light,
            "none",
            Some(PlayStatus::Paused),
            true,
        ),
        (
            "playing-album-light",
            DESKTOP,
            ThemeMode::Light,
            "none",
            Some(PlayStatus::Playing),
            true,
        ),
        (
            "paused-neutral-dark",
            DESKTOP,
            ThemeMode::Dark,
            "none",
            Some(PlayStatus::Paused),
            false,
        ),
        (
            "paused-neutral-light",
            DESKTOP,
            ThemeMode::Light,
            "none",
            Some(PlayStatus::Paused),
            false,
        ),
        (
            "lyrics-album-dark",
            DESKTOP,
            ThemeMode::Dark,
            "lyrics",
            Some(PlayStatus::Paused),
            true,
        ),
        (
            "queue-album-dark",
            DESKTOP,
            ThemeMode::Dark,
            "queue",
            Some(PlayStatus::Paused),
            true,
        ),
        (
            "phone-paused-album-dark",
            PHONE,
            ThemeMode::Dark,
            "none",
            Some(PlayStatus::Paused),
            true,
        ),
        (
            "phone-playing-album-light",
            PHONE,
            ThemeMode::Light,
            "none",
            Some(PlayStatus::Playing),
            true,
        ),
        (
            "phone-loading-neutral-dark",
            PHONE,
            ThemeMode::Dark,
            "none",
            Some(PlayStatus::Loading),
            false,
        ),
        ("phone-empty-dark", PHONE, ThemeMode::Dark, "none", None, true),
    ];

    for (name, size, mode, panel, status, album_colours) in cases {
        shot(&format!("now_playing/{name}"), size, mode, move |window, cx| {
            let slice = if album_colours {
                album_theme(mode, true)
            } else {
                neutral_theme(mode)
            };
            render_picture(panel, status, slice, window, cx)
        });
    }
}

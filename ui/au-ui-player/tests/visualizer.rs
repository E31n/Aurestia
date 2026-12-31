//! Interaction on the visualiser page, including when there is no sound to animate it.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{Intent, LyricsSlice, PlayStatus, PlaybackSlice, SettingKey, SettingsIntent, SettingsSlice};
use au_contracts::ids::{ArtistId, TrackId};
use au_contracts::lyrics::{LyricLine, LyricsDoc, LyricsOrigin, LyricsState, SyncLevel, Voice};
use au_contracts::model::{ArtistRef, AudioFormat, Codec, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_testkit::FakeEngine;
use au_ui_kit::testing::DESKTOP;
use au_ui_kit::{Nav, Registry, UiCx};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, point, px};
use serde_json::json;

fn draw(view: &mut VisualTestContext) {
    view.run_until_parked();
    view.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn open(cx: &mut TestAppContext) -> &mut VisualTestContext {
    open_with(cx, None, FakeEngine::new()).1
}

fn open_with<'a>(
    cx: &'a mut TestAppContext,
    style: Option<&str>,
    engine: Arc<FakeEngine>,
) -> (Arc<FakeEngine>, &'a mut VisualTestContext) {
    open_route(cx, RouteKind::Visualizer, style, engine)
}

fn open_route<'a>(
    cx: &'a mut TestAppContext,
    kind: RouteKind,
    style: Option<&str>,
    engine: Arc<FakeEngine>,
) -> (Arc<FakeEngine>, &'a mut VisualTestContext) {
    let route = Route {
        kind,
        id: None,
        text: style.map(str::to_owned),
    };
    let ui = cx.update(|cx| {
        au_ui_kit::init(cx);
        let mut registry = Registry::default();
        au_ui_player::now_playing::register(&mut registry);
        au_ui_player::visualizer::register(&mut registry);
        registry.install(cx);
        let ui = UiCx {
            engine: engine.clone(),
            nav: Nav::new(route.clone(), cx),
        };
        ui.share(cx);
        ui
    });
    let (_, view) = cx.add_window_view(|window, cx| {
        let page = Registry::open(route, &ui, window, cx);
        Root::new(page, window, cx)
    });
    view.simulate_resize(DESKTOP);
    draw(view);
    (engine, view)
}

fn sample_track() -> Track {
    Track {
        id: TrackId(7),
        title: "Night Train".into(),
        artists: vec![ArtistRef {
            id: ArtistId(1),
            name: "Kuro".into(),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 180_000,
        cover: None,
        versions: Vec::new(),
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn sample_lyrics(sync: SyncLevel) -> LyricsSlice {
    LyricsSlice {
        track: Some(TrackId(7)),
        state: LyricsState::Ready,
        doc: Some(Arc::new(LyricsDoc {
            origin: LyricsOrigin::Embedded,
            sync,
            lang: Some("en".into()),
            lines: vec![LyricLine {
                start_ms: 0,
                end_ms: 10_000,
                text: "Lights along the bay".into(),
                words: Vec::new(),
                voice: Voice::Main,
                ruby: Vec::new(),
                romanized: None,
                translation: Some("Luces en la bahia".into()),
            }],
            credits: Vec::new(),
        })),
        ..LyricsSlice::default()
    }
}

fn sample_playback() -> PlaybackSlice {
    PlaybackSlice {
        status: PlayStatus::Paused,
        track: Some(sample_track()),
        format: Some(AudioFormat {
            codec: Codec::Flac,
            sample_rate_hz: Some(48_000),
            bit_depth: Some(24),
            channels: Some(2),
            bitrate_kbps: None,
        }),
        position_ms: 1_000,
        duration_ms: 180_000,
        ..PlaybackSlice::default()
    }
}

fn shown(view: &mut VisualTestContext, id: &'static str) -> bool {
    view.update(|window, _| window.try_find(id).is_some())
}

#[gpui_kit::test]
fn controls_and_options_fit_a_phone(cx: &mut TestAppContext) {
    let view = open(cx);
    view.simulate_resize(gpui_kit::size(px(320.0), px(560.0)));
    view.simulate_keystrokes("o");
    draw(view);
    for id in ["visualizer-controls", "visualizer-options-panel"] {
        let bounds = view.update(|window, _| window.find(id).bounds());
        assert!(bounds.left() >= px(0.0) && bounds.right() <= px(320.0));
    }
    view.simulate_keystrokes("o");
    draw(view);
    assert!(!shown(view, "visualizer-options-panel"));
}

#[gpui_kit::test]
fn floating_bar_preserves_the_backdrop_and_clears_the_visualizer_tools(cx: &mut TestAppContext) {
    let view = open(cx);
    let bounds = |view: &mut VisualTestContext| {
        view.update(|window, _| {
            (
                window.find("visualizer-backdrop").bounds(),
                window.find("visualizer-controls").bounds(),
            )
        })
    };
    let (background, tools) = bounds(view);
    view.update(|window, cx| {
        let nav = UiCx::shared(cx).unwrap().nav.clone();
        nav.set_player_inset(px(124.), cx);
        window.refresh();
    });
    draw(view);
    draw(view);
    let (full, raised) = bounds(view);
    assert_eq!(background, full);
    let fade = view.update(|window, _| window.find("visualizer-bottom-scrim").bounds());
    assert_eq!(fade.bottom(), full.bottom());
    assert_eq!(raised.bottom(), tools.bottom() - px(124.));
}

#[gpui_kit::test]
fn chooser_fits_a_phone_and_dismisses_before_fullscreen(cx: &mut TestAppContext) {
    let view = open(cx);
    view.simulate_resize(gpui_kit::size(px(320.0), px(480.0)));
    view.simulate_keystrokes("f");
    draw(view);
    view.update(|window, cx| window.click("visualizer-choose", cx));
    draw(view);
    view.executor().advance_clock(Duration::from_secs(3));
    draw(view);
    let (panel, controls) = view.update(|window, _| {
        (
            window.find("visualizer-chooser").bounds(),
            window.find("visualizer-controls").bounds(),
        )
    });
    assert!(panel.left() >= px(0.0) && panel.right() <= px(320.0));
    assert!(panel.top() >= px(0.0) && panel.bottom() <= controls.top());
    let choice = view.update(|window, _| window.find("ring").bounds());
    assert!(choice.size.height >= px(36.0) && choice.bottom() <= panel.bottom());
    assert!(choice.left() >= panel.left() && choice.right() <= panel.right());
    view.simulate_keystrokes("escape");
    draw(view);
    assert!(!shown(view, "visualizer-chooser"));
    assert!(view.update(|window, _| window.is_fullscreen()));
}

#[gpui_kit::test]
fn keyboard_reveals_the_last_choice_on_a_phone(cx: &mut TestAppContext) {
    let (_, view) = open_with(cx, Some("ascii-line"), FakeEngine::new());
    view.simulate_resize(gpui_kit::size(px(320.), px(480.)));
    view.simulate_keystrokes("s");
    draw(view);
    view.update(|window, _| {
        let viewport = window.find("visualizer-choices").bounds();
        let selected = window.find("ascii-line");
        assert_eq!(selected.focused(), Some(true));
        let row = selected.bounds();
        assert!(
            row.top() >= viewport.top() && row.bottom() <= viewport.bottom(),
            "{row:?} outside {viewport:?}"
        );
    });
    view.simulate_keystrokes("tab");
    draw(view);
    draw(view);
    view.update(|window, _| {
        let panel = window.find("visualizer-choices").bounds();
        assert_eq!(window.find("text-wave").focused(), Some(true));
        let last = window.find("text-wave").bounds();
        assert!(
            last.top() >= panel.top() && last.bottom() <= panel.bottom(),
            "{last:?} outside {panel:?}"
        );
    });
    let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
    view.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    view.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    draw(view);
    assert!(!shown(view, "visualizer-chooser"));
    assert!(shown(view, "visualizer.text-wave"));
    view.update(|window, _| assert_eq!(window.find("visualizer-select-style").focused(), Some(true)));
}

#[gpui_kit::test]
fn space_activates_the_focused_choice_before_a_remapped_style_key(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut settings = SettingsSlice::default();
    Arc::make_mut(&mut settings.values).insert(
        SettingKey::Ui("shortcuts".into()),
        json!({"player.next-style": "space"}),
    );
    engine.set_settings(settings);
    let (_, view) = open_with(cx, None, engine);
    view.simulate_keystrokes("s");
    draw(view);
    assert!(shown(view, "visualizer-chooser"));
    view.update(|window, cx| window.press("space", cx));
    draw(view);
    assert!(!shown(view, "visualizer-chooser"));
    assert!(shown(view, "visualizer.bars"));
    view.update(|window, _| assert_eq!(window.find("visualizer-select-style").focused(), Some(true)));
}

#[gpui_kit::test]
fn chooser_selects_and_saves_a_style_and_keeps_panels_exclusive(cx: &mut TestAppContext) {
    let (engine, view) = open_with(cx, None, FakeEngine::new());
    view.simulate_keystrokes("o");
    draw(view);
    view.update(|window, cx| window.click("visualizer-choose", cx));
    draw(view);
    assert!(!shown(view, "visualizer-options-panel"));
    assert!(shown(view, "visualizer-chooser"));
    view.update(|window, cx| window.click("halo", cx));
    draw(view);
    assert!(shown(view, "visualizer.halo"));
    assert!(!shown(view, "visualizer-chooser"));
    assert!(engine.intents().iter().any(|intent| matches!(intent,
        Intent::Settings(SettingsIntent::Set {key, value})
            if *key == SettingKey::Ui("visualizer".into()) && value["style"] == "halo"
    )));
    view.simulate_keystrokes("o");
    draw(view);
    assert!(shown(view, "visualizer-rotate"));
}

#[gpui_kit::test]
fn seeking_while_paused_updates_the_lyric_overlay(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(sample_playback());
    engine.set_lyrics(sample_lyrics(SyncLevel::Line));
    let (engine, view) = open_with(cx, None, engine);
    assert!(shown(view, "visualizer-lyric"));
    engine.set_playback(PlaybackSlice {
        position_ms: 20_000,
        ..sample_playback()
    });
    draw(view);
    assert!(!shown(view, "visualizer-lyric"));

    let mut lyrics = sample_lyrics(SyncLevel::Line);
    let original = lyrics.doc.clone().unwrap();
    lyrics.drift_percent = 25;
    lyrics.offset_ms = 100;
    au_lyrics::timing::retime(
        Arc::make_mut(lyrics.doc.as_mut().unwrap()),
        &original,
        lyrics.drift_percent,
    );
    engine.set_lyrics(lyrics);
    for (position_ms, visible) in [(7_899, true), (7_900, false)] {
        engine.set_playback(PlaybackSlice {
            position_ms,
            ..sample_playback()
        });
        draw(view);
        assert_eq!(shown(view, "visualizer-lyric"), visible);
    }
}

#[gpui_kit::test]
fn embedded_visualizer_dismisses_one_layer_at_a_time(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(sample_playback());
    engine.set_settings(SettingsSlice {
        values: Arc::new(BTreeMap::from([(
            SettingKey::Ui("now-playing".into()),
            json!({ "panel": "visualizer" }),
        )])),
        ..SettingsSlice::default()
    });
    let (engine, view) = open_route(cx, RouteKind::Player, None, engine);
    view.update(|window, cx| window.click("visualizer-choose", cx));
    draw(view);
    assert!(shown(view, "visualizer-chooser"));
    view.simulate_keystrokes("escape");
    draw(view);
    assert!(!shown(view, "visualizer-chooser"));
    view.update(|window, _| assert_eq!(window.find("visualizer-select-style").focused(), Some(true)));

    view.update(|window, cx| window.click("visualizer-options-slot", cx));
    draw(view);
    assert!(shown(view, "visualizer-options-panel"));
    view.simulate_keystrokes("f");
    draw(view);
    assert!(shown(view, "visualizer-transport"));
    view.simulate_keystrokes("escape");
    draw(view);
    assert!(!shown(view, "visualizer-options-panel"));
    assert!(shown(view, "visualizer-transport"));
    view.update(|window, _| assert_eq!(window.find("visualizer-options").focused(), Some(true)));

    engine.set_playback(PlaybackSlice::default());
    draw(view);
    assert!(!view.update(|window, _| window.is_fullscreen()));
    view.simulate_keystrokes("f");
    draw(view);
    assert!(!view.update(|window, _| window.is_fullscreen()));

    view.update(|window, _| window.toggle_fullscreen());
    engine.set_playback(sample_playback());
    draw(view);
    view.simulate_keystrokes("f");
    draw(view);
    assert!(shown(view, "visualizer-transport"));
    engine.set_playback(PlaybackSlice::default());
    draw(view);
    assert!(view.update(|window, _| window.is_fullscreen()));
}

#[gpui_kit::test]
fn leaving_now_playing_restores_window_mode(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(sample_playback());
    engine.set_settings(SettingsSlice {
        values: Arc::new(BTreeMap::from([(
            SettingKey::Ui("now-playing".into()),
            json!({ "panel": "visualizer" }),
        )])),
        ..Default::default()
    });
    let (_, view) = open_route(cx, RouteKind::Player, None, engine);
    let nav = view.update(|_, cx| UiCx::shared(cx).unwrap().nav.clone());
    for already_full in [false, true] {
        if already_full {
            view.update(|window, _| window.toggle_fullscreen());
        }
        view.simulate_keystrokes("f");
        draw(view);
        assert!(shown(view, "visualizer-transport"));
        view.update(|_, cx| {
            nav.go(
                Route {
                    kind: RouteKind::Search,
                    id: None,
                    text: None,
                },
                cx,
            )
        });
        draw(view);
        assert_eq!(view.update(|window, _| window.is_fullscreen()), already_full);
        view.update(|_, cx| nav.back(cx));
        draw(view);
    }
}

#[gpui_kit::test]
fn now_playing_keeps_the_visualizer_in_its_panel_in_a_fullscreen_window(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(PlaybackSlice {
        status: PlayStatus::Playing,
        position_ms: 9_900,
        ..sample_playback()
    });
    engine.set_lyrics(sample_lyrics(SyncLevel::Line));
    engine.set_settings(SettingsSlice {
        values: Arc::new(BTreeMap::from([(
            SettingKey::Ui("now-playing".into()),
            json!({ "panel": "visualizer" }),
        )])),
        logins: Vec::new(),
    });
    let (engine, view) = open_route(cx, RouteKind::Player, None, engine);
    assert!(shown(view, "visualizer-lyric"));
    assert!(shown(view, "visualizer-fullscreen"));
    view.update(|window, cx| window.click("visualizer-fullscreen", cx));
    draw(view);
    assert!(view.update(|window, _| window.is_fullscreen()));
    assert!(shown(view, "visualizer-transport"));
    view.simulate_keystrokes("escape");
    draw(view);
    assert!(shown(view, "now-playing-visualizer-panel"));
    assert!(!view.update(|window, _| window.is_fullscreen()));
    view.update(|window, _| window.toggle_fullscreen());
    draw(view);
    assert!(!shown(view, "visualizer-transport"));
    view.simulate_keystrokes("f");
    draw(view);
    assert!(shown(view, "visualizer-transport"));
    view.update(|window, cx| window.click("visualizer-fullscreen", cx));
    draw(view);
    assert!(view.update(|window, _| window.is_fullscreen()));
    view.update(|window, _| {
        let panel = window.find("now-playing-visualizer-panel").bounds();
        let picture = window.find("visualizer-picture").bounds();
        assert!(picture.left() >= panel.left() && picture.right() <= panel.right());
        assert!(picture.top() >= panel.top() && picture.bottom() <= panel.bottom() - px(20.));

        // GPUI can split a rounded fill into a rectangular middle and separately masked edges.
        let scale = window.scale_factor();
        let mut saw_stage = false;
        for quad in window.painted_quads() {
            let painted = quad.bounds.intersect(&quad.content_mask.bounds);
            if painted.is_empty() || (painted.bottom().0 / scale - panel.bottom().as_f32()).abs() > 1. {
                continue;
            }
            let left = (painted.left().0 / scale - panel.left().as_f32()).abs() <= 1.;
            let right = (painted.right().0 / scale - panel.right().as_f32()).abs() <= 1.;
            if left || right {
                assert!(!left || quad.corner_radii.bottom_left.0 >= 19. * scale);
                assert!(!right || quad.corner_radii.bottom_right.0 >= 19. * scale);
                saw_stage |= (quad.bounds.top().0 / scale - panel.top().as_f32()).abs() <= 1.;
            }
        }
        assert!(saw_stage, "the embedded stage paints the panel's lower corners");
    });
    assert!(!shown(view, "visualizer-transport"));
    engine.set_mono_ms(160);
    view.executor().advance_clock(Duration::from_millis(160));
    draw(view);
    assert!(!shown(view, "visualizer-lyric"));
    view.executor().advance_clock(Duration::from_secs(3));
    draw(view);
    assert!(shown(view, "visualizer-watermark"));
    assert!(!shown(view, "visualizer-controls"));
    view.simulate_keystrokes("escape");
    draw(view);
    assert!(!shown(view, "visualizer-picture"));
    assert!(view.update(|window, _| window.is_fullscreen()));
}

#[gpui_kit::test]
fn fullscreen_hides_pointer_and_controls_with_windowed_watermark_disabled(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_settings(SettingsSlice {
        values: Arc::new(BTreeMap::from([(
            SettingKey::Ui("visualizer".into()),
            json!({ "watermark": false }),
        )])),
        logins: Vec::new(),
    });
    let (_, view) = open_with(cx, None, engine);
    view.simulate_keystrokes("f");
    draw(view);
    assert!(view.update(|window, _| window.is_fullscreen()));
    view.simulate_mouse_move(point(px(120.0), px(112.0)), None, Modifiers::default());
    draw(view);
    assert!(!view.update(|window, _| window.last_input_was_keyboard()));
    view.executor().advance_clock(Duration::from_millis(1999));
    draw(view);
    assert!(shown(view, "visualizer-controls"));
    view.executor().advance_clock(Duration::from_millis(1));
    draw(view);
    assert!(!shown(view, "visualizer-controls"));
    // The test platform does not implement cursor hiding. Check that the window received the hide request.
    assert!(view.update(|window, _| window.last_input_was_keyboard()));
    view.simulate_mouse_move(point(px(185.0), px(162.0)), None, Modifiers::default());
    draw(view);
    assert!(shown(view, "visualizer-controls"));
    assert!(!view.update(|window, _| window.last_input_was_keyboard()));
    view.simulate_keystrokes("escape");
    draw(view);
    assert!(!view.update(|window, _| window.is_fullscreen()));
    view.executor().advance_clock(Duration::from_secs(3));
    draw(view);
    assert!(shown(view, "visualizer-controls"));
}

#[gpui_kit::test]
fn brackets_switch_styles_without_stealing_seek_arrows(cx: &mut TestAppContext) {
    let view = open(cx);
    assert!(shown(view, "visualizer.bars"));
    for (key, id) in [
        ("right", "visualizer.bars"),
        ("left", "visualizer.bars"),
        ("]", "visualizer.mirror"),
        ("]", "visualizer.ring"),
        ("[", "visualizer.mirror"),
        ("[", "visualizer.bars"),
        ("[", "visualizer.text-wave"),
        ("]", "visualizer.bars"),
    ] {
        view.simulate_keystrokes(key);
        draw(view);
        assert!(shown(view, id), "{key} should show {id}");
    }
}

#[gpui_kit::test]
fn a_preexisting_global_key_takes_priority_over_a_new_style_default(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut settings = SettingsSlice::default();
    Arc::make_mut(&mut settings.values).insert(SettingKey::Ui("shortcuts".into()), json!({"mute": "]"}));
    engine.set_settings(settings);
    let (_, view) = open_with(cx, None, engine);
    view.simulate_keystrokes("]");
    draw(view);
    assert!(shown(view, "visualizer.bars"));
}

#[gpui_kit::test]
fn remapping_a_style_key_releases_its_default(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut settings = SettingsSlice::default();
    Arc::make_mut(&mut settings.values).insert(
        SettingKey::Ui("shortcuts".into()),
        json!({
        "player.next-style": "ctrl-tab", "player.previous-style":""
        }),
    );
    engine.set_settings(settings);
    let (_, view) = open_with(cx, None, engine);
    for key in ["]", "[", "left", "right"] {
        view.simulate_keystrokes(key);
        draw(view);
        assert!(shown(view, "visualizer.bars"));
    }
    view.simulate_keystrokes("ctrl-tab");
    draw(view);
    assert!(shown(view, "visualizer.mirror"));
}

#[gpui_kit::test]
fn remembers_style_and_switches_and_route_wins(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let (engine, view) = open_with(cx, None, engine);
    assert!(engine.intents().is_empty(), "opening must not write settings");

    view.simulate_keystrokes("]");
    draw(view);
    view.simulate_keystrokes("i");
    draw(view);
    let saved = engine
        .intents()
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::Settings(SettingsIntent::Set { key, value }) if key == SettingKey::Ui("visualizer".into()) => {
                Some(value)
            }
            _ => None,
        })
        .next_back()
        .expect("saved visualizer settings");
    assert_eq!(saved["style"], "mirror");
    assert_eq!(saved["info"], false);
    assert_eq!(saved["lyrics"], true);

    let mut values = BTreeMap::new();
    values.insert(
        SettingKey::Ui("visualizer".into()),
        json!({ "style": "wave", "info": false, "lyrics": true, "sensitivity": "strong", "density": "many" }),
    );
    let restored = FakeEngine::new();
    restored.set_settings(SettingsSlice {
        values: Arc::new(values.clone()),
        logins: Vec::new(),
    });
    let (restored, view) = open_with(cx, None, restored);
    assert!(shown(view, "visualizer.wave"));
    assert!(restored.intents().is_empty());

    let routed = FakeEngine::new();
    routed.set_settings(SettingsSlice {
        values: Arc::new(values),
        logins: Vec::new(),
    });
    let (routed, view) = open_with(cx, Some("ring"), routed);
    assert!(shown(view, "visualizer.ring"));
    assert!(
        routed.intents().is_empty(),
        "route override must not overwrite saved prefs"
    );
}

/// Every style has a setup of its own. The arrows belong to the sliders while somebody is in the panel.
#[gpui_kit::test]
fn a_style_is_set_up_in_the_panel(cx: &mut TestAppContext) {
    let (engine, view) = open_with(cx, None, FakeEngine::new());
    let saved = |engine: &FakeEngine| {
        engine
            .intents()
            .into_iter()
            .filter_map(|intent| match intent {
                Intent::Settings(SettingsIntent::Set { value, .. }) => Some(value["setups"].clone()),
                _ => None,
            })
            .next_back()
    };
    view.simulate_keystrokes("o");
    draw(view);
    assert!(shown(view, "visualizer-options-panel"));
    assert!(saved(&engine).is_none(), "looking writes nothing");
    view.update(|window, cx| window.click("visualizer-tips", cx));
    draw(view);
    assert_eq!(saved(&engine).expect("saved")["bars"]["look"], json!({ "tips": true }));

    view.simulate_keystrokes("right");
    draw(view);
    assert!(shown(view, "visualizer.bars"), "the style stays");
    view.update(|window, cx| window.click("visualizer-reset", cx));
    draw(view);
    assert_eq!(saved(&engine).expect("saved"), json!(null), "nothing is left of it");

    view.simulate_keystrokes("escape");
    draw(view);
    assert!(!shown(view, "visualizer-options-panel"));
    view.simulate_keystrokes("]");
    draw(view);
    assert!(shown(view, "visualizer.mirror"));
}

#[gpui_kit::test]
fn overlays_toggle_and_stay_in_fullscreen(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(sample_playback());
    engine.set_lyrics(sample_lyrics(SyncLevel::Line));
    let (_, view) = open_with(cx, None, engine);
    assert!(shown(view, "visualizer-info"));
    assert!(shown(view, "visualizer-lyric"));

    view.simulate_keystrokes("i");
    draw(view);
    assert!(!shown(view, "visualizer-info"));
    assert!(shown(view, "visualizer-lyric"));
    view.simulate_keystrokes("i");
    draw(view);
    assert!(shown(view, "visualizer-info"));

    view.simulate_keystrokes("y");
    draw(view);
    assert!(shown(view, "visualizer-info"));
    assert!(!shown(view, "visualizer-lyric"));
    view.simulate_keystrokes("y");
    draw(view);
    assert!(shown(view, "visualizer-lyric"));

    // Overlays remain visible when fullscreen hides the control pill.
    view.simulate_keystrokes("f");
    draw(view);
    view.executor().advance_clock(Duration::from_secs(2));
    draw(view);
    assert!(!shown(view, "visualizer-controls"));
    assert!(shown(view, "visualizer-info"));
    assert!(shown(view, "visualizer-lyric"));
}

#[gpui_kit::test]
fn unsynced_lyrics_show_no_lyric_overlay(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(sample_playback());
    engine.set_lyrics(sample_lyrics(SyncLevel::None));
    let (_, view) = open_with(cx, None, engine);
    assert!(shown(view, "visualizer-info"));
    assert!(!shown(view, "visualizer-lyric"));
}

#[gpui_kit::test]
fn options_anchor_to_controls_and_ring_has_rotate_and_gap(cx: &mut TestAppContext) {
    let (engine, view) = open_with(cx, Some("ring"), FakeEngine::new());
    view.simulate_keystrokes("o");
    draw(view);
    let (controls, panel) = view.update(|window, _| {
        (
            window.find("visualizer-controls").bounds(),
            window.find("visualizer-options-panel").bounds(),
        )
    });
    assert!(panel.bottom() <= controls.top(), "{panel:?} above {controls:?}");
    assert!(
        (f32::from(panel.right()) - f32::from(controls.right())).abs() <= 2.0,
        "panel right edge aligns with control pill: {panel:?} vs {controls:?}"
    );
    assert!(shown(view, "visualizer-rotate"));
    view.update(|window, cx| window.click("visualizer-rotate", cx));
    draw(view);
    let saved = engine
        .intents()
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::Settings(SettingsIntent::Set { value, .. }) => Some(value["setups"]["ring"].clone()),
            _ => None,
        })
        .next_back()
        .expect("saved ring setup");
    assert_eq!(saved["rotate"], json!(true));
    view.update(|window, cx| window.click("visualizer-reset", cx));
    draw(view);
}

#[gpui_kit::test]
fn fullscreen_info_moves_to_top_left_with_scrim(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(sample_playback());
    let (_, view) = open_with(cx, None, engine);

    view.simulate_resize(gpui_kit::size(px(1600.0), px(900.0)));
    draw(view);
    let windowed = view.update(|window, _| window.find("visualizer-info").bounds());
    assert!(windowed.left() < px(60.0), "{windowed:?}");
    assert!(windowed.top() < px(40.0), "{windowed:?}");
    assert!(shown(view, "visualizer-top-scrim"));

    view.simulate_keystrokes("f");
    draw(view);
    assert!(view.update(|window, _| window.is_fullscreen()));
    let fullscreen = view.update(|window, _| window.find("visualizer-info").bounds());
    assert!(fullscreen.left() < px(60.0), "{fullscreen:?}");
    assert!(fullscreen.top() < px(40.0), "{fullscreen:?}");
    assert!(fullscreen.bottom() < px(200.0), "{fullscreen:?}");
    assert!(shown(view, "visualizer-top-scrim"));

    view.simulate_keystrokes("i");
    draw(view);
    assert!(!shown(view, "visualizer-info"));
    assert!(!shown(view, "visualizer-top-scrim"));
    view.simulate_keystrokes("i");
    draw(view);
    assert!(shown(view, "visualizer-info"));
    assert!(shown(view, "visualizer-top-scrim"));

    // Narrow fullscreen keeps the details block top-left with contrast scrim.
    view.simulate_resize(gpui_kit::size(px(800.0), px(600.0)));
    draw(view);
    let narrow = view.update(|window, _| window.find("visualizer-info").bounds());
    assert!(narrow.left() < px(32.0), "{narrow:?}");
    assert!(narrow.top() < px(32.0), "{narrow:?}");
    assert!(shown(view, "visualizer-top-scrim"));

    // Idle fullscreen hides controls while keeping song details and top scrim visible.
    view.executor().advance_clock(Duration::from_secs(2));
    draw(view);
    assert!(!shown(view, "visualizer-controls"));
    assert!(shown(view, "visualizer-info"));
    assert!(shown(view, "visualizer-top-scrim"));

    // Leaving fullscreen on a wide window keeps the info block at top-left.
    view.simulate_resize(gpui_kit::size(px(1600.0), px(900.0)));
    view.simulate_keystrokes("escape");
    draw(view);
    let restored = view.update(|window, _| window.find("visualizer-info").bounds());
    assert!(restored.top() < px(40.0), "{restored:?}");
    assert!(shown(view, "visualizer-top-scrim"));
}

#[gpui_kit::test]
fn visualizer_options_keep_legacy_colours_without_showing_global_choices(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_settings(SettingsSlice {
        values: Arc::new(BTreeMap::from([(
            SettingKey::Ui("visualizer".into()),
            json!({"colorStyle": "expressive"}),
        )])),
        ..SettingsSlice::default()
    });
    let (engine, view) = open_with(cx, Some("halo"), engine);
    view.simulate_keystrokes("o");
    draw(view);
    for name in [
        "tonal",
        "vibrant",
        "expressive",
        "faithful",
        "mono",
        "visualizer-colours",
    ] {
        assert!(!shown(view, name), "global colour choice {name} belongs in Appearance");
    }
    view.update(|window, cx| window.click("visualizer-blurred-background", cx));
    draw(view);
    let saved = engine
        .intents()
        .into_iter()
        .rev()
        .find_map(|intent| match intent {
            Intent::Settings(SettingsIntent::Set { key, value }) if key == SettingKey::Ui("visualizer".into()) => {
                Some(value)
            }
            _ => None,
        })
        .expect("saved visualizer preferences");
    assert_eq!(saved["style"], "halo");
    assert_eq!(saved["colorStyle"], "expressive");
    assert_eq!(saved["blurredBackground"], false);
}

#[gpui_kit::test]
fn blurred_background_option_persists_and_survives_reset(cx: &mut TestAppContext) {
    let (engine, view) = open_with(cx, None, FakeEngine::new());
    assert!(shown(view, "visualizer-backdrop"));

    view.simulate_keystrokes("o");
    draw(view);
    assert!(shown(view, "visualizer-blurred-background"));
    view.update(|window, cx| window.click("visualizer-blurred-background", cx));
    draw(view);
    assert!(!shown(view, "visualizer-backdrop"));

    let saved = engine
        .intents()
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::Settings(SettingsIntent::Set { key, value }) if key == SettingKey::Ui("visualizer".into()) => {
                Some(value)
            }
            _ => None,
        })
        .next_back()
        .expect("saved visualizer settings");
    assert_eq!(saved["blurredBackground"], json!(false));

    // Resetting one style's look does not turn the page background back on.
    view.update(|window, cx| window.click("visualizer-tips", cx));
    draw(view);
    view.update(|window, cx| window.click("visualizer-reset", cx));
    draw(view);
    assert!(!shown(view, "visualizer-backdrop"));

    // Reopening from saved preferences preserves the disabled blurred background.
    let mut off_values = BTreeMap::new();
    off_values.insert(
        SettingKey::Ui("visualizer".into()),
        json!({ "style": "bars", "info": true, "lyrics": true, "blurredBackground": false }),
    );
    let restored = FakeEngine::new();
    restored.set_settings(SettingsSlice {
        values: Arc::new(off_values),
        logins: Vec::new(),
    });
    let (restored, view) = open_with(cx, None, restored);
    assert!(!shown(view, "visualizer-backdrop"));
    assert!(restored.intents().is_empty());

    // Older saved preferences without the field default to blurred background enabled.
    let mut legacy_values = BTreeMap::new();
    legacy_values.insert(
        SettingKey::Ui("visualizer".into()),
        json!({ "style": "bars", "info": true, "lyrics": true }),
    );
    let legacy = FakeEngine::new();
    legacy.set_settings(SettingsSlice {
        values: Arc::new(legacy_values),
        logins: Vec::new(),
    });
    let (legacy, view) = open_with(cx, None, legacy);
    assert!(shown(view, "visualizer-backdrop"));
    assert!(legacy.intents().is_empty());
}

#[gpui_kit::test]
fn spectrum_stays_fixed_as_lyric_layers_and_gaps_change(cx: &mut TestAppContext) {
    let (engine, view) = open_with(cx, Some("ring"), FakeEngine::new());
    engine.set_playback(sample_playback());
    let mut lyrics = sample_lyrics(SyncLevel::Line);
    lyrics.layers.translation = true;
    engine.set_lyrics(lyrics.clone());
    draw(view);
    let height =
        |view: &mut VisualTestContext| view.update(|window, _| window.find("visualizer-lyric").bounds().size.height);
    let picture = |view: &mut VisualTestContext| view.update(|window, _| window.find("visualizer-picture").bounds());
    let stable = picture(view);
    let translated = height(view);
    let primary =
        |view: &mut VisualTestContext| view.update(|window, _| window.find("visualizer-lyric-main").bounds().top());
    let primary_top = primary(view);
    Arc::make_mut(lyrics.doc.as_mut().unwrap()).lines[0].translation = None;
    engine.set_lyrics(lyrics);
    draw(view);
    assert_eq!(height(view), translated);
    assert_eq!(primary(view), primary_top);
    assert_eq!(picture(view), stable);
    engine.set_playback(PlaybackSlice {
        position_ms: 20_000,
        ..sample_playback()
    });
    draw(view);
    assert!(!shown(view, "visualizer-lyric"));
    assert_eq!(picture(view), stable);
}

#[gpui_kit::test]
fn fullscreen_reserves_the_same_footer_before_during_and_after_synced_lyrics(cx: &mut TestAppContext) {
    let (engine, view) = open_with(cx, Some("line"), FakeEngine::new());
    view.simulate_resize(gpui_kit::size(px(720.0), px(360.0)));
    view.simulate_keystrokes("f");
    engine.set_playback(sample_playback());
    draw(view);
    let picture = |view: &mut VisualTestContext| view.update(|window, _| window.find("visualizer-picture").bounds());
    let before = picture(view);
    assert!(before.bottom() > px(180.0), "the baseline stays below mid-screen");
    assert!(before.size.height > px(0.0));
    engine.set_lyrics(sample_lyrics(SyncLevel::Line));
    draw(view);
    assert_eq!(picture(view), before);
    view.update(|window, _| {
        let lyric = window.find("visualizer-lyric").bounds();
        assert!(lyric.top() >= before.bottom());
        assert!(lyric.bottom() <= window.find("visualizer-transport").bounds().top());
    });
    engine.set_lyrics(LyricsSlice::default());
    view.executor().advance_clock(Duration::from_secs(3));
    draw(view);
    assert_eq!(picture(view), before);
    assert!(!shown(view, "visualizer-transport"));
}

#[gpui_kit::test]
fn fullscreen_reserves_enabled_rows_and_centers_playback_independently(cx: &mut TestAppContext) {
    let (engine, view) = open_with(cx, Some("bars"), FakeEngine::new());
    view.simulate_resize(gpui_kit::size(px(1500.), px(900.)));
    view.simulate_keystrokes("f");
    engine.set_playback(sample_playback());
    let mut lyrics = sample_lyrics(SyncLevel::Line);
    let mut bottom = |romanized, translation| {
        lyrics.layers.romanized = romanized;
        lyrics.layers.translation = translation;
        engine.set_lyrics(lyrics.clone());
        draw(view);
        view.update(|window, _| window.find("visualizer-picture").bounds().bottom())
    };
    let one = bottom(false, false);
    let two = bottom(true, false);
    assert_eq!(two, bottom(false, true));
    let three = bottom(true, true);
    assert!(one > two && two > three);
    view.update(|window, _| {
        let transport = window.find("visualizer-transport").bounds();
        let tools = window.find("visualizer-controls").bounds();
        assert_eq!(transport.center().x, px(750.));
        assert!(tools.left() >= transport.right() + px(12.));
        assert!(tools.right() <= px(1500.));
    });
    view.simulate_resize(gpui_kit::size(px(900.), px(600.)));
    draw(view);
    view.update(|window, _| {
        let transport = window.find("visualizer-transport").bounds();
        let tools = window.find("visualizer-controls").bounds();
        assert_eq!(transport.center().x, px(450.));
        assert!(tools.bottom() <= transport.top());
    });
}

#[gpui_kit::test]
fn idle_visuals_leave_the_mark_clear_without_lyrics_or_transport(cx: &mut TestAppContext) {
    let (engine, view) = open_with(cx, Some("line"), FakeEngine::new());
    engine.set_playback(sample_playback());
    view.simulate_keystrokes("f l");
    draw(view);
    view.executor().advance_clock(Duration::from_secs(3));
    draw(view);
    assert!(!shown(view, "visualizer-transport"));
    view.update(|window, _| {
        let mark = window.find("visualizer-watermark").bounds();
        assert!(window.find("visualizer-picture").bounds().bottom() < mark.top());
    });
}

#[gpui_kit::test]
fn fullscreen_keeps_requested_playback_and_watermark_while_idle(cx: &mut TestAppContext) {
    let (engine, view) = open_with(cx, None, FakeEngine::new());
    engine.set_playback(sample_playback());
    view.simulate_keystrokes("f o");
    draw(view);
    view.update(|window, cx| window.click("visualizer-watermark-toggle", cx));
    draw(view);
    assert!(engine.intents().iter().any(|intent| matches!(intent,
        Intent::Settings(SettingsIntent::Set { key: SettingKey::Ui(key), value })
            if key == "visualizer" && value["watermark"] == false
    )));
    for id in ["visualizer-watermark-toggle", "visualizer-keep-playback"] {
        view.update(|window, cx| window.click(id, cx));
        draw(view);
    }
    assert!(engine.intents().iter().any(|intent| matches!(intent,
        Intent::Settings(SettingsIntent::Set { key: SettingKey::Ui(key), value })
            if key == "visualizer" && value["watermark"] == true && value["keepPlayback"] == true
    )));
    view.simulate_keystrokes("escape");
    view.simulate_resize(gpui_kit::size(px(320.0), px(480.0)));
    draw(view);
    view.executor().advance_clock(Duration::from_secs(3));
    draw(view);
    assert!(!shown(view, "visualizer-controls"));
    view.update(|window, cx| {
        let mark = window.find("visualizer-watermark").bounds();
        let controls = window.find("visualizer-transport").bounds();
        assert!(mark.bottom() <= controls.top());
        assert_eq!(controls.center().x, px(160.));
        window.click("visualizer-play", cx);
    });
    assert!(
        engine
            .intents()
            .iter()
            .any(|intent| matches!(intent, Intent::Playback(au_contracts::engine::PlaybackIntent::Toggle)))
    );
    view.simulate_keystrokes("escape");
    draw(view);
    assert!(!shown(view, "visualizer-transport"));
    assert!(!shown(view, "visualizer-watermark"));
    view.executor().advance_clock(Duration::from_secs(3));
    draw(view);
    assert!(
        shown(view, "visualizer-watermark"),
        "also available in the windowed visualizer"
    );
    view.simulate_keystrokes("o");
    draw(view);
    assert!(shown(view, "visualizer-options-panel"));
    assert!(!shown(view, "visualizer-watermark"));
}

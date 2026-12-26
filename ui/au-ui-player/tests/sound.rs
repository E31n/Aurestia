//! Sound editor, device profiles and the response heard by the player.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::time::Duration;

use au_contracts::audio::{EqCurve, GainMode, OutputDevice, OutputKind};
use au_contracts::engine::{
    DeviceProfile, EqOrigin, EqProfile, HeadphoneHit, Intent, PlaybackIntent, PlaybackSlice, Query, QueryResult,
    SoundIntent, SoundSlice,
};
use au_contracts::ids::EqProfileId;
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, shot, theme};
use au_ui_kit::{Control, Nav, Registry, UiCx, set_theme, t};
use au_ui_player::sound;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyView, App, ElementId, Modifiers, MouseButton, MouseDownEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    TestAppContext, TouchDragEvent, TouchPhase, VisualTestContext, Window, point, px, size,
};

fn route() -> Route {
    Route {
        kind: RouteKind::Sound,
        id: None,
        text: None,
    }
}

fn playback(curve: EqCurve) -> PlaybackSlice {
    let mut play = PlaybackSlice {
        output: Some(OutputDevice {
            key: "desk".into(),
            name: "Studio monitors".into(),
            kind: OutputKind::Speakers,
            is_default: true,
            sample_rate_hz: Some(48_000),
        }),
        ..PlaybackSlice::default()
    };
    play.dsp.eq = Some(curve);
    play.dsp.volume = 0.8;
    play
}

fn profiles(curve: EqCurve) -> SoundSlice {
    SoundSlice {
        eq_profiles: vec![
            EqProfile {
                id: EqProfileId(1),
                name: "flat".into(),
                origin: EqOrigin::Builtin,
                curve: EqCurve::flat(),
            },
            EqProfile {
                id: EqProfileId(2),
                name: "Night".into(),
                origin: EqOrigin::User,
                curve,
            },
        ],
        devices: vec![DeviceProfile {
            device: "desk".into(),
            name: "Studio monitors".into(),
            eq: Some(EqProfileId(2)),
            gain_mode: Some(GainMode::Album),
            quality: None,
            volume: Some(0.8),
        }],
        active_eq: Some(EqProfileId(2)),
    }
}

fn build(engine: Arc<FakeEngine>, window: &mut Window, cx: &mut App) -> AnyView {
    let ui = UiCx {
        engine,
        nav: Nav::new(route(), cx),
    };
    ui.share(cx);
    let mut registry = Registry::default();
    sound::register(&mut registry);
    assert!(registry.pages().iter().any(|page| page.id == "sound"));
    registry.install(cx);
    Registry::open(route(), &ui, window, cx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>) -> &mut VisualTestContext {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = build(engine, window, cx);
        Root::new(view, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    cx.simulate_accessibility_activation();
    frame(cx);
    frame(cx);
    cx
}

fn center(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Point<Pixels> {
    cx.update(|window, _| window.find(id).bounds().center())
}

fn click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    cx.update(|window, cx| window.click(id, cx));
    frame(cx);
}

fn shown(cx: &mut VisualTestContext) -> String {
    frame(cx);
    cx.update(|window, _| window.debug_a11y_tree_json())
        .expect("accessible page")
}

fn edited(engine: &FakeEngine) -> EqCurve {
    let Some(Intent::Playback(PlaybackIntent::SetEq { curve: Some(curve) })) = engine.intents().last().cloned() else {
        panic!("expected a new curve");
    };
    curve
}

#[gpui_kit::test]
fn embedded_sound_fills_settings_and_wraps_presets(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut play = playback(EqCurve::flat());
    play.dsp.pitch_semitones = -12.;
    engine.set_playback(play);
    let mut sound = profiles(EqCurve::flat());
    for i in 3..=7 {
        sound.eq_profiles.push(EqProfile {
            id: EqProfileId(i),
            name: format!("Preset {i}"),
            origin: EqOrigin::User,
            curve: EqCurve::flat(),
        });
    }
    engine.set_sound(sound);
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let editor = engine.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let route = Route {
            kind: RouteKind::Settings,
            ..route()
        };
        let ui = UiCx {
            engine: editor,
            nav: Nav::new(route.clone(), cx),
        };
        ui.share(cx);
        let mut registry = Registry::default();
        sound::register(&mut registry);
        let row = &registry.pages()[0].rows[0];
        assert_eq!(row.label, "sound.equalizer");
        let Control::Custom(open) = row.control else {
            panic!("expected Sound editor")
        };
        registry.install(cx);
        let view = open(route, ui, window, cx);
        Root::new(view, window, cx)
    });
    for width in [900., 260.] {
        cx.simulate_resize(size(px(width), px(1500.)));
        frame(cx);
        cx.update(|window, _| {
            let graph = window.find("sound-graph").bounds();
            assert_eq!(graph.size.width, px(width));
            let presets = window.find("sound-presets").bounds();
            for i in 0..7usize {
                let preset = window.find(("sound-preset", i)).bounds();
                assert!(preset.left() >= presets.left() && preset.right() <= presets.right());
                assert!(preset.bottom() <= presets.bottom());
            }
            let gain = window.find("sound.gain-track").bounds();
            let fade = window.find("sound.crossfade-track").bounds();
            assert!(gain.size.height >= px(44.) && gain.size.width >= px(200.));
            assert!(fade.top() - gain.bottom() >= px(12.));
            let pitch = window.find("sound.pitch-value").bounds();
            assert!(pitch.left() >= graph.left() && pitch.right() <= graph.right());
        });
    }
    click(cx, ("sound-band", 4usize));
    let gain = cx.update(|window, _| {
        let first = window.find(("sound-preset", 0usize)).bounds();
        let last = window.find(("sound-preset", 6usize)).bounds();
        assert!(last.top() >= first.bottom());
        let graph = window.find("sound-graph").bounds();
        let value = window.find("sound-band-value").bounds();
        assert!(value.left() >= graph.left() && value.right() <= graph.right());
        window.find("sound.gain-track").bounds()
    });
    cx.simulate_click(point(gain.left() + px(30.), gain.top() + px(3.)), Modifiers::none());
    frame(cx);
    assert!(edited(&engine).preamp_db < 0.);
}

#[gpui_kit::test]
fn drag_sets_frequency_and_gain(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(EqCurve::flat()));
    let cx = open(cx, engine.clone());
    let start = center(cx, ("sound-band", 5usize));
    let next = center(cx, ("sound-band", 6usize));
    let end = point(next.x, next.y - px(59.0));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
    frame(cx);
    let band = edited(&engine).bands[5];
    assert!((band.freq_hz - 2000.0).abs() < 15.0);
    assert!((band.gain_db - 7.5).abs() < 0.15);
    for dy in 1..=30 {
        cx.simulate_mouse_move(
            point(end.x, end.y + px(dy as f32)),
            MouseButton::Left,
            Modifiers::none(),
        );
    }
    let last = point(end.x, end.y + px(30.0));
    cx.simulate_mouse_up(last, MouseButton::Left, Modifiers::none());
    frame(cx);
    assert_eq!(engine.intents().len(), 1, "coalesce moves in the same interval");
    cx.executor().advance_clock(Duration::from_millis(35));
    frame(cx);
    assert_eq!(engine.intents().len(), 2);
    assert!(
        (edited(&engine).bands[5].gain_db - 3.7).abs() < 0.15,
        "deliver the last position"
    );
}

#[gpui_kit::test]
fn wheel_sets_q_and_double_click_resets(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(EqCurve::flat()));
    let cx = open(cx, engine.clone());
    let position = center(cx, ("sound-band", 2usize));
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0.0, 1.0)),
        ..Default::default()
    });
    frame(cx);
    assert!(edited(&engine).bands[2].q > EqCurve::flat().bands[2].q);
    cx.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::none());
    frame(cx);
    assert_eq!(edited(&engine), EqCurve::flat());
}

#[gpui_kit::test]
fn keyboard_edits_each_band(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(EqCurve::flat()));
    let cx = open(cx, engine.clone());
    click(cx, ("sound-band", 3usize));
    cx.simulate_keystrokes("tab right up shift-up");
    frame(cx);
    let curve = edited(&engine);
    let band = curve.bands[4];
    assert!(band.freq_hz > 500.0 && band.gain_db > 0.0 && band.q > EqCurve::flat().bands[4].q);
    assert_eq!(curve.bands[3], EqCurve::flat().bands[3]);
    cx.simulate_keystrokes("delete");
    frame(cx);
    assert_eq!(edited(&engine), EqCurve::flat());
}

#[test]
fn curve_equals_filter() {
    let mut curve = EqCurve::flat();
    curve.preamp_db = -2.0;
    curve.bands[2].gain_db = 6.5;
    curve.bands[6].gain_db = -3.0;
    curve.bands[6].q = 4.0;
    for rate in [44_100, 48_000, 96_000] {
        let plot = sound::response_plot(&curve, rate);
        let hz: Vec<_> = plot.iter().map(|&(freq, _)| freq).collect();
        assert!(hz.len() >= 512 && hz.windows(2).all(|pair| pair[0] < pair[1]));
        assert!((hz[0] - 20.0).abs() < 0.1 && (hz[hz.len() - 1] - 20_000.0).abs() < 0.1);
        for ((_, db), expected) in plot.iter().zip(au_dsp::eq::response(&curve, &hz, rate)) {
            assert!((db - expected).abs() < 0.1);
        }
    }
}

#[gpui_kit::test]
fn phone_targets_and_touch_drag(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(EqCurve::flat()));
    let cx = open(cx, engine.clone());
    cx.simulate_resize(size(px(412.0), px(840.0)));
    frame(cx);
    for i in 0..10usize {
        let bounds = cx.update(|window, _| window.find(("sound-band", i)).bounds());
        assert!(bounds.size.width >= px(44.0) && bounds.size.height >= px(44.0));
        assert!(bounds.origin.x >= px(0.0) && bounds.origin.x + bounds.size.width <= px(412.0));
    }
    let start = center(cx, ("sound-band", 4usize));
    let end = point(start.x + px(9.0), start.y - px(28.0));
    for (phase, position) in [
        (TouchPhase::Started, start),
        (TouchPhase::Moved, end),
        (TouchPhase::Ended, end),
    ] {
        cx.simulate_event(TouchDragEvent {
            phase,
            start_position: start,
            position,
        });
    }
    frame(cx);
    let curve = edited(&engine);
    assert!(curve.bands[4].freq_hz > 500.0 && curve.bands[4].gain_db > 3.0);
    assert_eq!(curve.bands[5], EqCurve::flat().bands[5]);
}

#[gpui_kit::test]
fn compare_button(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut curve = EqCurve::flat();
    curve.preamp_db = -6.0;
    engine.set_playback(playback(curve.clone()));
    let cx = open(cx, engine.clone());
    let at = center(cx, "sound-compare");
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    frame(cx);
    let held = engine.intents();
    assert!(held.contains(&Intent::Playback(PlaybackIntent::SetEq { curve: None })));
    assert!(held.iter().any(
        |intent| matches!(intent, Intent::Playback(PlaybackIntent::SetVolume { value })
        if (value.powi(3) - 0.8_f32.powi(3) * 10.0_f32.powf(-6.0 / 20.0)).abs() < 0.001)
    ));
    let mut bypass = playback(curve.clone());
    bypass.dsp.eq = None;
    engine.set_playback(bypass);
    frame(cx);
    cx.simulate_mouse_up(point(px(5.0), px(5.0)), MouseButton::Left, Modifiers::none());
    frame(cx);
    let released = engine.intents();
    assert!(released[held.len()..].contains(&Intent::Playback(PlaybackIntent::SetEq { curve: Some(curve) })));
    assert!(released[held.len()..].contains(&Intent::Playback(PlaybackIntent::SetVolume { value: 0.8 })));
}

#[gpui_kit::test]
fn clipping_warning(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut curve = EqCurve::flat();
    curve.bands[5].gain_db = 6.0;
    engine.set_playback(playback(curve));
    let cx = open(cx, engine.clone());
    assert!(shown(cx).contains(t!("sound.clipping").as_ref()));
    click(cx, "sound-headroom");
    let fixed = edited(&engine);
    assert!((fixed.preamp_db + 6.0).abs() < 0.11);
    assert!(au_dsp::eq::response(&fixed, &[1000.0], 48_000)[0] <= 0.01);
    assert!(!shown(cx).contains(t!("sound.clipping").as_ref()));
}

#[gpui_kit::test]
fn headphone_search(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.answer(
        Query::Headphones {
            text: "Aurora".into(),
            limit: 8,
        },
        QueryResult::Headphones(vec![HeadphoneHit {
            key: "aurora-1".into(),
            name: "Aurora One".into(),
            measured_by: "Studio".into(),
        }]),
    );
    let cx = open(cx, engine.clone());
    click(cx, "sound-headphones");
    click(cx, "sound-search");
    cx.simulate_input("Aurora");
    frame(cx);
    assert!(shown(cx).contains("Aurora One"));
    click(cx, ("sound-hit", 0usize));
    assert_eq!(
        engine.intents(),
        vec![Intent::Sound(SoundIntent::UseHeadphones { key: "aurora-1".into() })]
    );
}

#[gpui_kit::test]
fn profile_bar(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(EqCurve::flat()));
    let cx = open(cx, engine.clone());
    assert!(shown(cx).contains("Studio monitors"));
    assert!(shown(cx).contains(t!("sound.unsaved").as_ref()));
    engine.set_sound(profiles(EqCurve::flat()));
    let page = shown(cx);
    assert!(page.contains("Night") && page.contains("80%") && page.contains(t!("sound.album").as_ref()));
    click(cx, "sound-keep");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Sound(SoundIntent::SaveDevice { device: "desk".into() }))
    );
    click(cx, "sound-forget");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Sound(SoundIntent::ForgetDevice { device: "desk".into() }))
    );
    let mut other = playback(EqCurve::flat());
    let output = other.output.as_mut().expect("test output");
    output.name = "Travel buds".into();
    output.key = "buds".into();
    engine.set_playback(other);
    let page = shown(cx);
    assert!(page.contains("Travel buds") && page.contains(t!("sound.unsaved").as_ref()));
    assert!(!page.contains("80%"));
}

#[gpui_kit::test]
fn saved_curves(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut night = EqCurve::flat();
    night.bands[1].gain_db = -3.0;
    engine.set_sound(profiles(night.clone()));
    let cx = open(cx, engine.clone());
    click(cx, ("sound-preset", 1usize));
    assert_eq!(edited(&engine), night);
    click(cx, "sound-save");
    click(cx, "sound-name");
    cx.simulate_input("Quiet");
    frame(cx);
    click(cx, "sound-save-as");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Sound(SoundIntent::SaveEq {
            id: None,
            name: "Quiet".into(),
            curve: night,
        }))
    );
}

#[gpui_kit::test]
fn speed_pitch_and_silence(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut play = playback(EqCurve::flat());
    play.dsp.speed = 1.25;
    play.dsp.pitch_semitones = -2.0;
    engine.set_playback(play);
    let cx = open(cx, engine.clone());
    cx.simulate_resize(size(DESKTOP.width, px(1000.)));
    let page = shown(cx);
    assert!(page.contains("1.25×") && page.contains("-2 semitones"), "{page}");
    assert!(
        !engine.intents().iter().any(|i| matches!(
            i,
            Intent::Playback(PlaybackIntent::SetSpeed { .. } | PlaybackIntent::SetPitch { .. })
        )),
        "opening the page changes nothing"
    );
    click(cx, "sound-fade-on-pause");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Playback(PlaybackIntent::SetFadeOnPause { on: false }))
    );
    click(cx, "sound-skip-silence");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Playback(PlaybackIntent::SetSkipSilence { on: true }))
    );
}

#[gpui_kit::test]
fn skip_crossfade_needs_a_duration(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut play = playback(EqCurve::flat());
    engine.set_playback(play.clone());
    let cx = open(cx, engine.clone());
    let label = t!("sound.crossfade-on-skip");
    assert!(!shown(cx).contains(label.as_ref()));
    play.dsp.crossfade_ms = 500;
    engine.set_playback(play);
    frame(cx);
    assert!(shown(cx).contains(label.as_ref()));
    click(cx, "sound-crossfade-on-skip");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Playback(PlaybackIntent::SetCrossfadeOnSkip { on: true }))
    );
}

#[test]
fn sound_pictures() {
    std::fs::create_dir_all(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/shots/sound")).expect("picture folder");
    for (name, dimensions, mode) in [
        ("desktop-dark", DESKTOP, ThemeMode::Dark),
        ("phone-light", size(px(412.0), px(840.0)), ThemeMode::Light),
    ] {
        shot(&format!("sound/{name}"), dimensions, mode, |window, cx| {
            let engine = FakeEngine::new();
            let mut curve = EqCurve::flat();
            curve.preamp_db = -4.0;
            for (band, db) in curve
                .bands
                .iter_mut()
                .zip([2.0, 2.5, 0.5, -2.0, -3.0, -1.0, 1.0, 2.0, 0.5, -2.0])
            {
                band.gain_db = db;
            }
            engine.set_playback(playback(curve.clone()));
            engine.set_sound(profiles(curve));
            build(engine, window, cx)
        });
    }
}

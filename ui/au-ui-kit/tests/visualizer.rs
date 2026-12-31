//! The same signal in a small tile and on the whole stage.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use au_contracts::audio::{PcmTap, TapInfo};
use au_contracts::engine::{PlayStatus, PlaybackSlice};
use au_contracts::theme::ThemeMode;
use au_contracts::widget::SpectrumLook;
use au_dsp::spectrum::Frame;
use au_testkit::FakeEngine;
use au_ui_kit::testing::draw;
use au_ui_kit::visualizer::{DisplayFrame, Kind, Looked, Part, Style, spectrum, steady_wave};
use au_ui_kit::{Nav, Tokens, UiCx, home};
use gpui_kit::component::Root;
use gpui_kit::{
    AppContext as _, Bounds, Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
    VisualTestContext, Window, WindowVisibility, canvas, div, point, px, size,
};

struct Set(Looked, Arc<DisplayFrame>);

impl Render for Set {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (style, frame) = (self.0.clone(), self.1.clone());
        let theme = *Tokens::get(cx);
        div().size_full().bg(theme.background).child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let ink = [theme.viz1, theme.viz2, theme.viz3];
                    style.paint(&frame, bounds, 48, 1.0, ink, window);
                },
            )
            .size_full(),
        )
    }
}

struct Still(Kind, Arc<DisplayFrame>);

impl Render for Still {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.0;
        let frame = self.1.clone();
        let theme = *Tokens::get(cx);
        div().size_full().bg(theme.background).child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    style.paint(&frame, bounds, 64, 1.0, [theme.viz1, theme.viz2, theme.viz3], window);
                },
            )
            .size_full(),
        )
    }
}

fn fixture() -> DisplayFrame {
    let mut display = DisplayFrame::default();
    let mut sound = Frame::default();
    for tick in 0..96 {
        let t = tick as f32 * 0.19;
        sound.bars = (0..128)
            .map(|i| {
                let x = i as f32 * 0.15;
                (0.52 + 0.31 * (x + t).sin() + 0.17 * (2.7 * x - t).cos()).powi(2)
            })
            .collect();
        sound.wave = (0..128).map(|i| 0.5 + 0.4 * (i as f32 * 0.22 + t).sin()).collect();
        display.advance(Some(&sound), 0.05, false);
    }
    display
}

#[test]
fn each_style_with_a_fixed_frame() {
    let frame = Arc::new(fixture());
    assert_eq!(Kind::ALL.len(), 18);
    for (width, height) in [(1920, 1080), (96, 64)] {
        let mut seen = std::collections::HashSet::new();
        for style in Kind::ALL {
            let frame = frame.clone();
            let picture = draw(
                size(px(width as f32), px(height as f32)),
                ThemeMode::Dark,
                move |_, cx| cx.new(|_| Still(style, frame)).into(),
            )
            .expect("draw the visualiser");
            assert_eq!(picture.dimensions(), (width, height));
            let background = picture.get_pixel(0, 0);
            if style == Kind::Halo {
                assert_ne!(
                    picture.get_pixel(width / 2, height / 2),
                    background,
                    "Halo must be filled behind the cover"
                );
            }
            let ink = picture.pixels().filter(|pixel| *pixel != background).count();
            assert!(ink > (width * height / 1000) as usize, "{style:?} is empty");
            assert!(
                ink < (width * height * 9 / 10) as usize,
                "{style:?} fills the entire tile"
            );
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hasher::write(&mut hash, picture.as_raw());
            assert!(
                seen.insert(std::hash::Hasher::finish(&hash)),
                "{style:?} repeats another style"
            );
            if std::env::var_os("UPDATE_SHOTS").is_some() {
                let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/shots/visualizer");
                std::fs::create_dir_all(&folder).expect("picture folder");
                picture
                    .save(folder.join(format!("{style:?}-{width}.png")))
                    .expect("save picture");
            }
        }
    }
}

#[test]
fn artwork_styles_rotate_across_history_columns_only_when_enabled() {
    // Hold the spectrum steady and advance by exactly one history column
    // per frame. Reusing the column timer would give every frame angle zero.
    let sound = Frame {
        bars: (0..128).map(|i| if i < 18 { 1.0 } else { 0.1 }).collect(),
        ..Frame::default()
    };
    let render = |kind: Kind, rotate: bool, ticks: usize| {
        let mut frame = DisplayFrame::default();
        for _ in 0..ticks {
            frame.advance(Some(&sound), 0.05, false);
        }
        let style = kind.with(SpectrumLook::default()).rotate(rotate);
        draw(size(px(240.0), px(240.0)), ThemeMode::Dark, move |_, cx| {
            cx.new(|_| Set(style, Arc::new(frame))).into()
        })
        .expect("render visualizer")
    };
    for kind in [Kind::Ring, Kind::Burst, Kind::Spokes, Kind::Halo] {
        assert!(kind.around_art());
        assert!(render(kind, false, 40) == render(kind, false, 60), "{kind:?} drifted");
        assert!(
            render(kind, true, 40) != render(kind, true, 60),
            "{kind:?} stayed still"
        );
    }
}

/// What a style offers changes its picture, and what it does not offer does not.
#[test]
fn new_styles_react_to_the_same_audio_in_a_small_tile() {
    let active = Arc::new(fixture());
    let rest = Arc::new(DisplayFrame::default());
    for kind in [
        Kind::Spokes,
        Kind::Halo,
        Kind::Ridges,
        Kind::Matrix,
        Kind::Led,
        Kind::AsciiLine,
    ] {
        let render = |frame| {
            draw(size(px(160.0), px(96.0)), ThemeMode::Dark, move |_, cx| {
                cx.new(|_| Still(kind, frame)).into()
            })
            .expect("draw visualizer")
        };
        assert!(
            render(active.clone()) != render(rest.clone()),
            "{kind:?} ignored the frame"
        );
    }
}

#[test]
fn dots_send_a_pulse_across_the_grid_only_when_motion_and_echo_are_enabled() {
    let render = |beat, reduced, echo| {
        let mut frame = DisplayFrame::default();
        frame.advance(
            Some(&Frame {
                beat,
                ..Frame::default()
            }),
            0.016,
            reduced,
        );
        frame.advance(Some(&Frame::default()), 0.16, reduced);
        let style = Kind::Dots.with(SpectrumLook {
            echo,
            ..SpectrumLook::default()
        });
        draw(size(px(320.0), px(180.0)), ThemeMode::Dark, move |_, cx| {
            cx.new(|_| Set(style, Arc::new(frame))).into()
        })
        .expect("render dots")
    };
    for (reduced, echo) in [(false, true), (true, true), (false, false)] {
        assert_eq!(
            render(0.0, reduced, echo) != render(1.0, reduced, echo),
            echo && !reduced
        );
    }
}

#[test]
fn ridges_retain_the_previous_spectrum_behind_the_live_edge() {
    let render = |history: f32| {
        let mut frame = DisplayFrame::default();
        for tick in 0..48 {
            let data = Frame {
                bars: vec![if tick < 24 { history } else { 0.7 }; 128],
                ..Frame::default()
            };
            frame.advance(Some(&data), 0.05, false);
        }
        draw(size(px(300.0), px(180.0)), ThemeMode::Dark, move |_, cx| {
            cx.new(|_| Still(Kind::Ridges, Arc::new(frame))).into()
        })
        .expect("render ridges")
    };
    assert!(render(0.0) != render(1.0));
}

#[test]
fn fade_is_visible_without_a_colour_gradient() {
    let frame = Arc::new(fixture());
    let defaults = SpectrumLook::default();
    assert!(!defaults.echo && !defaults.tips);
    for kind in Kind::ALL.into_iter().filter(|kind| kind.parts().contains(&Part::Fade)) {
        let render = |fade| {
            let look = SpectrumLook {
                fade,
                ..SpectrumLook::default()
            };
            let frame = frame.clone();
            draw(size(px(320.), px(200.)), ThemeMode::Dark, move |_, cx| {
                cx.new(|_| Set(kind.with(look).gradient(false), frame)).into()
            })
            .expect("draw a single-colour spectrum")
        };
        assert!(render(true) != render(false), "{kind:?}");
    }
}

#[test]
fn every_offered_part_changes_the_picture() {
    let frame = Arc::new(fixture());
    let drawn = |kind: Kind, look: SpectrumLook| {
        let frame = frame.clone();
        draw(size(px(240.0), px(135.0)), ThemeMode::Dark, move |_, cx| {
            cx.new(|_| Set(kind.with(look), frame)).into()
        })
        .expect("draw the visualiser")
    };
    type Change = fn(&mut SpectrumLook);
    let changes: [(Part, Change); 10] = [
        (Part::Thickness, |look| look.thickness = 40),
        (Part::Length, |look| look.length = 40),
        (Part::Rounding, |look| look.rounding = 100),
        (Part::Segments, |look| look.segments = true),
        (Part::Tips, |look| look.tips = true),
        (Part::Echo, |look| look.echo = true),
        (Part::Hole, |look| look.hole = 60),
        (Part::Flip, |look| look.flip = true),
        (Part::Centred, |look| look.centred = true),
        (Part::Fade, |look| look.fade = false),
    ];
    for kind in Kind::ALL {
        let usual = drawn(kind, SpectrumLook::default());
        let mut all = SpectrumLook::default();
        for (part, change) in changes {
            let mut look = SpectrumLook::default();
            change(&mut look);
            let differs = drawn(kind, look) != usual;
            // The second layer of the burst are the rings of a beat, and nothing beats here.
            if (kind, part) != (Kind::Burst, Part::Echo) {
                assert_eq!(differs, kind.parts().contains(&part), "{kind:?} {part:?}");
            }
            if part != Part::Flip {
                change(&mut all);
            }
        }
        let picture = drawn(kind, all);
        let background = picture.get_pixel(0, 0);
        assert!(picture.pixels().any(|pixel| pixel != background), "{kind:?} is empty");
    }
}

#[derive(Default)]
struct Tap(AtomicUsize);

impl PcmTap for Tap {
    fn latest(&self, out: &mut [f32]) -> TapInfo {
        self.0.fetch_add(1, Ordering::Relaxed);
        for (i, sample) in out.iter_mut().enumerate() {
            *sample = (i as f32 * 0.068).sin() * 0.35;
        }
        TapInfo {
            sample_rate_hz: 48_000,
            written: out.len() as u32,
            playing: true,
        }
    }
}

struct Tiles;

impl Render for Tiles {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().children(
            [(Kind::Bars, 12), (Kind::Wave, 32), (Kind::Ring, 64)]
                .map(|(style, bars)| div().w(px(96.0)).h(px(64.0)).child(spectrum(style, bars, 1.0, None))),
        )
    }
}

fn playback(status: PlayStatus) -> PlaybackSlice {
    PlaybackSlice {
        status,
        ..PlaybackSlice::default()
    }
}

fn open(cx: &mut TestAppContext, tap: Option<Arc<dyn PcmTap>>) -> (Arc<FakeEngine>, &mut VisualTestContext) {
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Playing));
    engine.set_tap(tap);
    cx.update(|cx| {
        au_ui_kit::init(cx);
        UiCx {
            engine: engine.clone(),
            nav: Nav::new(home(), cx),
        }
        .share(cx);
    });
    let (_, view) = cx.add_window_view(|window, cx| {
        let tiles = cx.new(|_| Tiles);
        Root::new(tiles, window, cx)
    });
    view.simulate_resize(size(px(320.0), px(100.0)));
    view.run_until_parked();
    (engine, view)
}

fn paint(view: &mut VisualTestContext) -> usize {
    view.update(|window, cx| {
        let requested = window.simulate_next_frame(cx);
        window.refresh();
        window.draw(cx).clear(cx);
        requested
    })
}

#[gpui_kit::test]
fn live_bars_promote_the_pending_widget_tick_without_a_second_clock(cx: &mut TestAppContext) {
    struct Stage;
    impl Render for Stage {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(spectrum(Kind::Ring, 16, 1., None))
                .child(div().absolute().inset_0().child(au_ui_kit::visualizer::stage_spectrum(
                    Kind::Bars.with(SpectrumLook::default()),
                    32,
                    1.,
                    None,
                )))
        }
    }
    let engine = FakeEngine::new();
    engine.set_playback(playback(PlayStatus::Playing));
    engine.set_tap(Some(Arc::new(Tap::default())));
    cx.update(|cx| {
        au_ui_kit::init(cx);
        UiCx {
            engine: engine.clone(),
            nav: Nav::new(home(), cx),
        }
        .share(cx);
    });
    let (_, view) = cx.add_window_view(|window, cx| {
        let stage = cx.new(|_| Stage);
        Root::new(stage, window, cx)
    });
    view.run_until_parked();
    engine.set_mono_ms(67);
    paint(view);
    view.update(|window, cx| {
        engine.set_mono_ms(83);
        assert_eq!(window.simulate_next_frame(cx), 1);
        assert_eq!(window.simulate_next_frame(cx), 0);
    });
}

#[gpui_kit::test]
fn playback_decorations_share_one_frame_and_skip_intermediate_redraws(cx: &mut TestAppContext) {
    let (engine, view) = open(cx, Some(Arc::new(Tap::default())));
    engine.set_mono_ms(50);
    paint(view);
    engine.set_mono_ms(67);
    paint(view);
    // Simulate within one update: the test platform automatically repaints
    // notified views between updates. No new draw should be scheduled until
    // an actual paint requests it again.
    view.update(|window, cx| {
        engine.set_mono_ms(83);
        assert_eq!(window.simulate_next_frame(cx), 1);
        engine.set_mono_ms(100);
        assert_eq!(window.simulate_next_frame(cx), 1);
        engine.set_mono_ms(116);
        assert_eq!(window.simulate_next_frame(cx), 0);
    });
}

#[gpui_kit::test]
fn many_share_one_analysis(cx: &mut TestAppContext) {
    let tap = Arc::new(Tap::default());
    let (engine, view) = open(cx, Some(tap.clone()));
    for time in [16, 32, 48] {
        engine.set_mono_ms(time);
        let before = tap.0.load(Ordering::Relaxed);
        paint(view);
        assert_eq!(tap.0.load(Ordering::Relaxed), before + 1);
    }
    view.simulate_visibility_change(WindowVisibility::Hidden);
    let before = tap.0.load(Ordering::Relaxed);
    paint(view);
    assert_eq!(paint(view), 0);
    assert_eq!(tap.0.load(Ordering::Relaxed), before);
}

#[gpui_kit::test]
fn outside_the_viewport_skips_the_tap(cx: &mut TestAppContext) {
    let tap = Arc::new(Tap::default());
    let (_, view) = open(cx, Some(tap.clone()));
    paint(view);
    let window = view.update(|window, _| window.window_handle());
    let strip = Bounds {
        origin: point(px(300.0), px(0.0)),
        size: size(px(20.0), px(100.0)),
    };
    view.simulate_window_visual_viewport_change(window, strip);
    let before = tap.0.load(Ordering::Relaxed);
    paint(view);
    assert_eq!(paint(view), 0);
    assert_eq!(tap.0.load(Ordering::Relaxed), before);
}

#[gpui_kit::test]
fn stops_when_paused(cx: &mut TestAppContext) {
    let tap = Arc::new(Tap::default());
    let (engine, view) = open(cx, Some(tap.clone()));
    engine.set_mono_ms(50);
    paint(view);
    engine.set_playback(playback(PlayStatus::Paused));
    let before = tap.0.load(Ordering::Relaxed);
    engine.set_mono_ms(66);
    assert!(paint(view) > 0);
    engine.set_mono_ms(82);
    assert!(paint(view) > 0, "peaks should still be falling");
    for step in 1..=60 {
        engine.set_mono_ms(82 + step * 50);
        paint(view);
    }
    assert_eq!(paint(view), 0);
    assert_eq!(tap.0.load(Ordering::Relaxed), before);
}

#[gpui_kit::test]
fn no_samples_available(cx: &mut TestAppContext) {
    let (_, view) = open(cx, None);
    paint(view);
    assert_eq!(paint(view), 0);
    view.update(|window, _| assert!(window.painted_quads().len() >= 12, "resting bars remain visible"));
}

#[test]
fn reduced_motion_follows_slowly_and_returns_to_rest() {
    let sound = Frame {
        bars: vec![1.0; 128],
        wave: vec![1.0; 128],
        ..Frame::default()
    };
    let mut normal = DisplayFrame::default();
    let mut calm = DisplayFrame::default();
    normal.advance(Some(&sound), 0.02, false);
    calm.advance(Some(&sound), 0.02, true);
    assert!(calm.bars()[0] > 0.0 && calm.bars()[0] < normal.bars()[0] * 0.2);
    let high = normal.bars()[0];
    normal.advance(None, 0.02, false);
    assert!(normal.bars()[0] < high && normal.bars()[0] > high * 0.8);
    assert!(normal.peaks()[0] > normal.bars()[0]);
    for _ in 0..120 {
        calm.advance(None, 0.02, true);
        normal.advance(None, 0.02, false);
    }
    for display in [calm, normal] {
        assert!(display.bars().iter().chain(display.peaks()).all(|&v| v == 0.0));
    }
}

#[test]
fn every_style_is_named_and_round_trips() {
    let mut names = std::collections::HashSet::new();
    for expected in [
        "bars",
        "mirror",
        "ring",
        "burst",
        "wave",
        "strings",
        "dots",
        "ascii",
        "spectrogram",
        "line",
        "fill",
        "text-wave",
        "spokes",
        "halo",
        "ridges",
        "matrix",
        "led",
        "ascii-line",
    ] {
        let style = Kind::named(expected).unwrap_or_else(|| panic!("missing style {expected}"));
        assert_eq!(style.name(), expected);
        assert_eq!(Kind::named(&expected.to_ascii_uppercase()), Some(style));
    }
    for style in Kind::ALL {
        let name = style.name();
        assert!(names.insert(name), "duplicate name {name}");
        assert_eq!(Kind::named(name), Some(style));
    }
}

/// They answer to the music and never turn by themselves, so both sides stay the same.
#[test]
fn artwork_styles_stand_still() {
    let mut frame = fixture();
    let sound = Frame {
        bars: (0..128).map(|i| if i % 32 < 12 { 0.9 } else { 0.2 }).collect(),
        wave: vec![0.5; 128],
        level: 0.6,
        low: 0.8,
        beat: 0.0,
    };
    for _ in 0..200 {
        frame.advance(Some(&sound), 0.02, false);
    }
    let frame = Arc::new(frame);
    for style in Kind::ALL.into_iter().filter(|style| style.around_art()) {
        let frame = frame.clone();
        let picture = draw(size(px(200.0), px(200.0)), ThemeMode::Dark, move |_, cx| {
            cx.new(|_| Still(style, frame)).into()
        })
        .expect("draw a round style");
        let (w, h) = picture.dimensions();
        let ground = picture.get_pixel(0, 0);
        let ink = |x: u32, y: u32| picture.get_pixel(x, y) != ground;
        let uneven = (0..h)
            .flat_map(|y| (0..w / 2).map(move |x| (x, y)))
            .filter(|&(x, y)| ink(x, y) != ink(w - 1 - x, y))
            .count() as u32;
        assert!(uneven < w * h / 100, "{style:?}: {uneven} of {} differ", w * h / 2);
    }
}

#[test]
fn small_tile_120_by_60_draws_every_style() {
    let frame = Arc::new(fixture());
    for style in Kind::ALL {
        let frame = frame.clone();
        let picture = draw(size(px(120.0), px(60.0)), ThemeMode::Dark, move |_, cx| {
            cx.new(|_| Still(style, frame)).into()
        })
        .expect("draw 120x60 tile");
        let background = picture.get_pixel(0, 0);
        let ink = picture.pixels().filter(|pixel| *pixel != background).count();
        assert!(ink > 10, "{style:?} is empty at 120x60");
        assert!(ink < (120 * 60 * 9 / 10), "{style:?} fills the entire 120x60 tile");
    }
}

#[test]
fn beat_bass_energy_and_accelerating_fall() {
    let mut frame = DisplayFrame::default();
    let sound = Frame {
        bars: (0..128).map(|i| if i < 16 { 0.9 } else { 0.3 }).collect(),
        wave: vec![0.7; 128],
        level: 0.6,
        low: 0.8,
        beat: 1.0,
    };
    assert!(frame.advance(Some(&sound), 0.02, false));
    assert!((frame.beat() - 1.0).abs() < 0.001);
    assert!(frame.bass() > 0.0 && frame.bass() <= 1.0);
    assert!(frame.energy() > 0.0 && frame.energy() <= 1.0);

    // Beat falls to rest in about 0.35 s.
    let quiet = Frame {
        bars: vec![0.5; 128],
        wave: vec![0.5; 128],
        level: 0.5,
        low: 0.5,
        beat: 0.0,
    };
    for _ in 0..18 {
        frame.advance(Some(&quiet), 0.02, false);
    }
    assert!(frame.beat() < 0.05);

    // Bars accelerate as they fall.
    let mut fall = DisplayFrame::default();
    let high = Frame {
        bars: vec![1.0; 128],
        wave: vec![0.5; 128],
        ..Frame::default()
    };
    for _ in 0..10 {
        fall.advance(Some(&high), 0.02, false);
    }
    let y0 = fall.bars()[0];
    fall.advance(None, 0.02, false);
    let y1 = fall.bars()[0];
    fall.advance(None, 0.02, false);
    let y2 = fall.bars()[0];
    assert!(y1 - y2 > y0 - y1, "fall should speed up: {} vs {}", y0 - y1, y1 - y2);

    // Everything comes to rest and advance returns false.
    let mut still = true;
    for _ in 0..200 {
        still = frame.advance(None, 0.05, false);
        if !still {
            break;
        }
    }
    assert!(!still, "display frame must come to rest");
    assert_eq!(frame.beat(), 0.0);
    assert_eq!(frame.bass(), 0.0);
    assert_eq!(frame.energy(), 0.0);
    assert!(
        frame
            .bars()
            .iter()
            .chain(frame.peaks())
            .chain(frame.wave())
            .all(|&v| v == 0.0)
    );
}

#[test]
fn steady_wave_locks_a_held_sine_and_lifts_quiet_audio() {
    let make_sine =
        |amp: f32, phase: f32| -> Vec<f32> { (0..4096).map(|i| (i as f32 * 0.057 + phase).sin() * amp).collect() };
    let a = make_sine(0.4, 0.0);
    let b = make_sine(0.4, 1.37);
    let mut peak_a = 0.0;
    let mut peak_b = 0.0;
    let mut out_a = [0.0_f32; 128];
    let mut out_b = [0.0_f32; 128];
    steady_wave(&a, &mut peak_a, 0.016, &mut out_a);
    steady_wave(&b, &mut peak_b, 0.016, &mut out_b);

    let max_diff = out_a
        .iter()
        .zip(&out_b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0_f32, f32::max);
    assert!(max_diff < 0.05, "held sine drifted by {max_diff}");
    assert!(
        out_a[0].abs() < 0.05 && out_a[1] > out_a[0],
        "must start rising at zero"
    );

    // Quiet signal is lifted by the decaying peak.
    let quiet = make_sine(0.02, 0.5);
    let mut q_peak = 0.0;
    let mut q_out = [0.0_f32; 128];
    steady_wave(&quiet, &mut q_peak, 0.016, &mut q_out);
    let q_max = q_out.iter().fold(0.0_f32, |m, &v| m.max(v.abs()));
    assert!(q_max > 0.85, "quiet sine should stay visible: max={q_max}");

    // Silence decays back to zero.
    let silence = [0.0_f32; 64];
    for _ in 0..200 {
        steady_wave(&silence, &mut q_peak, 0.05, &mut q_out);
    }
    assert_eq!(q_peak, 0.0);
    assert!(q_out.iter().all(|&v| v == 0.0));
}

#[test]
fn curve_and_wave_smooth_transitions_and_rest() {
    let high = Frame {
        bars: vec![1.0; 128],
        wave: vec![1.0; 128],
        ..Frame::default()
    };
    let low = Frame {
        bars: vec![0.0; 128],
        wave: vec![0.0; 128],
        ..Frame::default()
    };

    // Two-pole curve and wave ease in without snapping, and reduced motion stays calm.
    let mut normal = DisplayFrame::default();
    let mut calm = DisplayFrame::default();
    normal.advance(Some(&high), 0.02, false);
    calm.advance(Some(&high), 0.02, true);
    assert!(normal.curve()[0] > 0.0 && normal.curve()[0] < normal.bars()[0]);
    assert!(calm.curve()[0] > 0.0 && calm.curve()[0] < normal.curve()[0] * 0.2);
    assert!(normal.wave()[0] > 0.0 && normal.wave()[0] < 0.7);
    assert!(calm.wave()[0] > 0.0 && calm.wave()[0] < normal.wave()[0] * 0.2);

    // Attack rises faster than release falls over the same interval.
    let mut attack = DisplayFrame::default();
    let mut release = DisplayFrame::default();
    for _ in 0..80 {
        release.advance(Some(&high), 0.02, false);
    }
    let peak_curve = release.curve()[0];
    let peak_wave = release.wave()[0];
    for _ in 0..2 {
        attack.advance(Some(&high), 0.02, false);
        release.advance(Some(&low), 0.02, false);
    }
    assert!(attack.curve()[0] > peak_curve - release.curve()[0]);
    assert!(attack.wave()[0] > peak_wave - release.wave()[0]);

    // Flipping wave polarity eases across zero instead of jumping in one frame.
    let mut flip = DisplayFrame::default();
    for _ in 0..80 {
        flip.advance(Some(&high), 0.02, false);
    }
    flip.advance(Some(&low), 0.02, false);
    assert!(flip.wave()[0] > 0.0 && flip.wave()[0] < peak_wave);

    // Both normal and reduced motion settle to exact zero and stop animating within 2.4 s.
    for reduced in [false, true] {
        let mut frame = DisplayFrame::default();
        for _ in 0..100 {
            frame.advance(Some(&high), 0.02, reduced);
        }
        let mut moving = true;
        for _ in 0..120 {
            moving = frame.advance(None, 0.02, reduced);
        }
        assert!(!moving, "frame must stop animating (reduced={reduced})");
        assert!(
            frame
                .bars()
                .iter()
                .chain(frame.curve())
                .chain(frame.peaks())
                .chain(frame.wave())
                .all(|&v| v == 0.0),
            "every envelope must return to exact zero (reduced={reduced})"
        );
    }
}

#[test]
fn curve_and_wave_are_framerate_independent() {
    let high = Frame {
        bars: vec![1.0; 128],
        wave: vec![1.0; 128],
        ..Frame::default()
    };
    let mut fps_50 = DisplayFrame::default();
    let mut fps_100 = DisplayFrame::default();
    for _ in 0..2 {
        fps_50.advance(Some(&high), 0.02, false);
    }
    for _ in 0..4 {
        fps_100.advance(Some(&high), 0.01, false);
    }
    assert!((fps_50.curve()[0] - fps_100.curve()[0]).abs() < 0.06);
    assert!((fps_50.wave()[0] - fps_100.wave()[0]).abs() < 0.06);
}

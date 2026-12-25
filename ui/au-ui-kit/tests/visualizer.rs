//! The same signal in a small tile and on the whole stage.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use au_contracts::audio::{PcmTap, TapInfo};
use au_contracts::engine::{PlayStatus, PlaybackSlice};
use au_contracts::theme::ThemeMode;
use au_dsp::spectrum::Frame;
use au_testkit::FakeEngine;
use au_ui_kit::testing::draw;
use au_ui_kit::visualizer::{DisplayFrame, Kind, Style, spectrum};
use au_ui_kit::{Nav, Tokens, UiCx, home};
use gpui_kit::component::Root;
use gpui_kit::{
    AppContext as _, Bounds, Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
    VisualTestContext, Window, WindowVisibility, canvas, div, point, px, size,
};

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
    assert_eq!(Kind::ALL.len(), 9);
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

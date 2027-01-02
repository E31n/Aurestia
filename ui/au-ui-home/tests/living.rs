//! Living pictures through the Home route, including the frame used by hit testing.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use au_contracts::engine::{EngineApi as _, HomeIntent, HomeSlice, Intent};
use au_contracts::home::{ArtState, Reaction, SoundRef};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::clip::decoded_bytes;
use au_ui_kit::testing::{shot, theme};
use au_ui_kit::{cover_windows, set_theme};
use gpui_kit::component::Root;
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, WindowVisibility, point, px, size};
use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};
use serde_json::{Value, json};
use support::{document, engine, fixture, page};

struct Movie(PathBuf);

impl Movie {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join(format!(
            "living-{}-{}.gif",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut gif = GifEncoder::new(std::fs::File::create(&path).expect("create test clip"));
        for width in [3, 6] {
            let pixels = RgbaImage::from_fn(6, 10, |x, _| Rgba([245, 188, 38, if x < width { 255 } else { 0 }]));
            gif.encode_frame(Frame::from_parts(pixels, 0, 0, Delay::from_numer_denom_ms(100, 1)))
                .expect("encode frame");
        }
        Self(path)
    }

    fn ready(&self) -> ArtState {
        ArtState::Ready {
            path: self.0.to_string_lossy().into_owned(),
            width: 6,
            height: 10,
            moving: true,
            page: None,
        }
    }
}

impl Drop for Movie {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn lobby(reactions: Vec<Value>) -> HomeSlice {
    let mut doc = document();
    doc.layouts = Default::default();
    doc.scene = Default::default();
    doc.motion.pointer = 0.;
    doc.hero = Some(
        serde_json::from_value(json!({
            "art":{"kind":"builtin","id":"muse-01"}, "reactions":reactions
        }))
        .expect("hero"),
    );
    fixture(doc)
}

fn tap() -> Value {
    json!({"when":"tap","clip":{"kind":"file","path":"reply.gif"},"gesture":"hop",
           "say":"Ready to play?", "sound":{"kind":"skin","name":"press"},
           "action":{"name":"next","grants":[]}})
}

fn paint(view: &mut VisualTestContext) -> usize {
    view.run_until_parked();
    view.update(|window, cx| {
        let count = window.simulate_next_frame(cx);
        window.refresh();
        window.draw(cx).clear(cx);
        count
    })
}

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>, reduced: bool) -> &mut VisualTestContext {
    let mut look = theme(ThemeMode::Dark);
    look.reduce_motion = reduced;
    engine.set_theme(look);
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&engine.slices().theme.borrow(), cx);
    });
    let (_, view) =
        cx.add_window_view(|window, cx| Root::new(page(au_ui_kit::home(), engine, window, cx).1, window, cx));
    view.simulate_resize(size(px(320.), px(180.)));
    paint(view);
    paint(view);
    view
}

fn bytes(view: &mut VisualTestContext) -> usize {
    view.run_until_parked();
    view.update(|_, cx| decoded_bytes(cx))
}

fn actions(engine: &FakeEngine) -> Vec<String> {
    engine
        .intents()
        .into_iter()
        .filter_map(|i| match i {
            Intent::Home(HomeIntent::Act { action }) => Some(action.name),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
fn clips_wait_until_needed(cx: &mut TestAppContext) {
    let movie = Movie::new();
    let mut slice = lobby(vec![tap(); 24]);
    for i in 0..24 {
        slice.pictures.insert(format!("hero/{i}"), movie.ready());
    }
    let engine = engine(slice);
    let view = open(cx, engine.clone(), false);
    assert_eq!(bytes(view), 0);
    view.simulate_click(point(px(140.), px(90.)), Modifiers::none());
    assert_eq!(actions(&engine), ["next"]);
    paint(view);
    assert!(bytes(view) > 0);
    paint(view);
    engine.set_mono_ms(250);
    paint(view);
    paint(view);
    assert_eq!(bytes(view), 0, "release a finished one-shot");
}

#[gpui_kit::test]
fn the_intro_waits_behind_the_startup_screen(cx: &mut TestAppContext) {
    let movie = Movie::new();
    let mut slice = lobby(vec![json!({"when":"open","clip":{"kind":"file","path":"intro.gif"},
        "sound":{"kind":"skin","name":"press"}})]);
    slice.pictures.insert("hero/0".into(), movie.ready());
    let engine = engine(slice);
    cx.update(|cx| cover_windows(true, cx));
    let view = open(cx, engine.clone(), false);
    let sounds = || {
        let sent = engine.intents();
        sent.iter()
            .filter(|i| matches!(i, Intent::Home(HomeIntent::Sound { .. })))
            .count()
    };
    for now in [100, 1_000, 5_000] {
        engine.set_mono_ms(now);
        paint(view);
        assert!(bytes(view) > 0, "its first picture is ready at {now}");
        assert_eq!(sounds(), 0);
    }
    view.update(|_, cx| cover_windows(false, cx));
    for now in [5_020, 5_090] {
        engine.set_mono_ms(now);
        paint(view);
        assert!(bytes(view) > 0, "it begins now, not five seconds ago");
        assert_eq!(sounds(), 1);
    }
    for now in [5_150, 5_300, 5_310] {
        engine.set_mono_ms(now);
        paint(view);
    }
    assert_eq!(bytes(view), 0, "it ends");
}

#[gpui_kit::test]
fn action_does_not_wait_for_the_clip(cx: &mut TestAppContext) {
    let movie = Movie::new();
    let mut slice = lobby(vec![tap()]);
    slice.hero = movie.ready();
    slice.pictures.insert(
        "hero/0".into(),
        ArtState::Loading {
            fallback: "muse-01".into(),
        },
    );
    let engine = engine(slice);
    let view = open(cx, engine.clone(), true);
    let first = bytes(view);
    assert!(first > 0);
    view.simulate_click(point(px(140.), px(90.)), Modifiers::none());
    let sent = engine.intents();
    assert!(sent.iter().any(|i| matches!(i, Intent::Home(HomeIntent::Act { action })
        if action.name == "next" && action.grants.as_deref() == Some(&[]))));
    assert!(sent.iter().any(
        |i| matches!(i, Intent::Home(HomeIntent::Sound { sound: SoundRef::Skin { name } })
        if name == "press")
    ));
    engine.set_mono_ms(150);
    paint(view);
    view.simulate_click(point(px(190.), px(90.)), Modifiers::none());
    assert_eq!(actions(&engine), ["next"], "right half stays transparent");
    assert_eq!(bytes(view), first);
}

#[gpui_kit::test]
fn keyboard_and_screen_reader(cx: &mut TestAppContext) {
    let engine = engine(lobby(vec![tap()]));
    let view = open(cx, engine.clone(), true);
    view.simulate_accessibility_activation();
    paint(view);
    view.update(|window, cx| window.focus_next(cx));
    paint(view);
    view.simulate_keystrokes("enter");
    paint(view);
    assert_eq!(actions(&engine), ["next"]);
    let tree = |view: &mut VisualTestContext| {
        let data = view.update(|window, _| window.debug_a11y_tree_json()).expect("tree");
        let tree: Value = serde_json::from_str(&data).expect("JSON");
        tree["nodes"]
            .as_object()
            .expect("nodes")
            .values()
            .any(|n| n["aria"]["role"] == "Status" && n["aria"]["label"] == "Ready to play?")
    };
    assert!(tree(view));
    engine.set_mono_ms(5000);
    paint(view);
    assert!(!tree(view));
}

#[gpui_kit::test]
fn stops_when_nobody_looks(cx: &mut TestAppContext) {
    let movie = Movie::new();
    let mut slice = lobby(vec![tap()]);
    slice.scene = movie.ready();
    slice.hero = movie.ready();
    let view = open(cx, engine(slice), false);
    assert!(bytes(view) > 0);
    view.simulate_visibility_change(WindowVisibility::Hidden);
    paint(view);
    assert_eq!(paint(view), 0);
    assert_eq!(bytes(view), 0);
}

#[gpui_kit::test]
fn broken_clip_keeps_the_loop(cx: &mut TestAppContext) {
    let movie = Movie::new();
    let broken = Movie::new();
    std::fs::write(&broken.0, b"GIF89a").expect("truncate clip");
    let mut slice = lobby(vec![tap()]);
    slice.hero = movie.ready();
    slice.pictures.insert("hero/0".into(), broken.ready());
    let scene: Reaction = serde_json::from_value(json!({"when":"tap","action":"scene"})).expect("scene tap");
    Arc::make_mut(&mut slice.doc).scene.reactions.push(scene);
    let engine = engine(slice);
    let view = open(cx, engine.clone(), false);
    let right = point(px(190.), px(90.));
    view.simulate_click(right, Modifiers::none());
    view.simulate_click(point(px(140.), px(90.)), Modifiers::none());
    paint(view);
    paint(view);
    engine.set_mono_ms(150);
    paint(view);
    view.simulate_click(right, Modifiers::none());
    assert_eq!(actions(&engine), ["scene", "next", "next"]);
}

#[gpui_kit::test]
fn background_hold_wins_over_the_settings_shortcut(cx: &mut TestAppContext) {
    let mut slice = lobby(Vec::new());
    Arc::make_mut(&mut slice.doc).scene.reactions =
        serde_json::from_value(json!([{"when":"hold","action":"hold"}])).expect("scene hold");
    let engine = engine(slice);
    let view = open(cx, engine.clone(), true);
    let at = point(px(20.), px(90.));
    for button in [gpui_kit::MouseButton::Right, gpui_kit::MouseButton::Left] {
        view.simulate_mouse_down(at, button, Modifiers::none());
        if button == gpui_kit::MouseButton::Left {
            engine.set_mono_ms(700);
            view.executor().advance_clock(std::time::Duration::from_millis(700));
            paint(view);
        }
        view.simulate_mouse_up(at, button, Modifiers::none());
    }
    assert_eq!(actions(&engine), ["hold", "hold"]);
}

#[gpui_kit::test]
fn flipped_spots_and_scene_fallback(cx: &mut TestAppContext) {
    let movie = Movie::new();
    let mut slice = lobby(vec![
        json!({"when":"tap","spot":[0.,0.,0.5,1.],"action":"side"}),
        json!({"when":"tap","spot":[0.1,0.4,0.2,0.2],"action":"middle"}),
    ]);
    let doc = Arc::make_mut(&mut slice.doc);
    doc.hero.as_mut().expect("hero").flip = true;
    doc.scene.reactions = serde_json::from_value(json!([
        {"when":"tap","action":"scene"}, {"when":"hold","action":"hold"}
    ]))
    .expect("background reactions");
    slice.hero = movie.ready();
    let engine = engine(slice);
    let view = open(cx, engine.clone(), true);
    paint(view);
    for x in [190., 167., 140.] {
        view.simulate_click(point(px(x), px(90.)), Modifiers::none());
    }
    view.simulate_mouse_down(
        point(px(190.), px(90.)),
        gpui_kit::MouseButton::Right,
        Modifiers::none(),
    );
    assert_eq!(actions(&engine), ["middle", "side", "scene", "hold"]);
}

#[test]
fn character_speaks() {
    let slice = lobby(vec![json!({"when":"open","say":"Ready to play?"})]);
    std::fs::create_dir_all(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/shots/living"))
        .expect("shot directory");
    shot(
        "living/hello",
        size(px(640.), px(360.)),
        ThemeMode::Dark,
        |window, cx| page(au_ui_kit::home(), engine(slice), window, cx).1,
    );
}

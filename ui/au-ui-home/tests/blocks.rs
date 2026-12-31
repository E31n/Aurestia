//! Block layout, slice updates and input, including the stage's actual gesture dispatcher.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{
    CoverData, EngineApi as _, Intent, PlayStatus, PlaybackIntent, PlaybackSlice, Query, QueryResult, WidgetIntent,
    WidgetsSlice,
};
use au_contracts::ids::CoverId;
use au_contracts::theme::ThemeMode;
use au_contracts::widget::{Block, Live, Node, WidgetFrame};
use au_testkit::FakeEngine;
use au_ui_home::blocks::{self, BlockCx, BlockTree};
use au_ui_kit::testing::{draw, shot, theme};
use au_ui_kit::{Nav, Registry, UiCx, home};
use gpui_kit::component::Root;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Hsla, IntoElement, Modifiers, MouseButton, ParentElement as _, Render,
    ScrollDelta, ScrollEvent, ScrollSource, StyleRefinement, Styled as _, TestAppContext, TouchPhase,
    VisualTestContext, Window, div, point, px, size,
};
use serde_json::{Value, json};

fn frame(root: Value) -> WidgetFrame {
    WidgetFrame {
        root: serde_json::from_value(root).expect("frame block"),
        revision: 1,
    }
}

fn text(value: &str) -> Value {
    json!({"kind":"text","value":{"kind":"fixed","value":value},"role":"body","color":"ink",
        "align":"start","lines":1,"scale":1})
}

fn engine() -> Arc<FakeEngine> {
    let engine = FakeEngine::new();
    engine.set_theme(theme(ThemeMode::Dark));
    let mut home = engine.slices().home.borrow().as_ref().clone();
    home.skin = Arc::new(
        au_theme::skin::builtin_skins()
            .expect("skins")
            .into_iter()
            .find(|skin| skin.id == "aurestia.signal")
            .expect("Signal skin"),
    );
    home.doc = Arc::new(
        serde_json::from_value(json!({
            "id":"test", "layouts":{"landscape":{"tiles":[{"id":"tile","widget":"queues","rect":[0,0,80,45]}]}}
        }))
        .expect("test lobby"),
    );
    engine.set_home(home);
    engine.set_widgets(WidgetsSlice {
        installed: vec![
            serde_json::from_value(json!({"id":"queues","name":"Queue","version":"1","author":"",
                "kind":"blocks","origin":"builtin","grants":["do:playback","do:sound","do:queue","do:library"],
                "min":[1,1],"default":[40,20],"max":[80,45],"settings":[],"state":{"kind":"ready"}
            }))
            .expect("widget"),
        ],
        ..WidgetsSlice::default()
    });
    engine
}

fn shared(engine: Arc<FakeEngine>, cx: &mut App) -> UiCx {
    let ui = UiCx {
        engine,
        nav: Nav::new(home(), cx),
    };
    ui.share(cx);
    ui
}

struct Preview {
    ui: UiCx,
    frame: WidgetFrame,
    tree: BlockTree,
    instance: &'static str,
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut blocks = BlockCx::new(&self.ui, &mut self.tree, self.instance, "queues", 4., cx);
        div()
            .size_full()
            .child(blocks::draw(&self.frame, window.viewport_size(), &mut blocks))
    }
}

fn open(
    cx: &mut TestAppContext,
    engine: Arc<FakeEngine>,
    frame: WidgetFrame,
) -> (Entity<Preview>, &mut VisualTestContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        au_ui_kit::set_theme(&engine.slices().theme.borrow(), cx);
    });
    let mut preview = None;
    let (_, view) = cx.add_window_view(|window, cx| {
        let ui = shared(engine, cx);
        let body = cx.new(|_| Preview {
            ui,
            frame,
            tree: BlockTree::default(),
            instance: "tile",
        });
        preview = Some(body.clone());
        Root::new(body, window, cx)
    });
    view.simulate_resize(size(px(320.), px(160.)));
    paint(view);
    (preview.expect("preview"), view)
}

fn paint(view: &mut VisualTestContext) {
    view.run_until_parked();
    view.update(|window, cx| window.simulate_next_frame(cx));
    view.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
}

fn picture(name: &str, root: Value) {
    std::fs::create_dir_all("tests/shots/blocks").expect("picture folder");
    let frame = frame(root);
    let engine = engine();
    if name == "hand" {
        covers(&engine);
    }
    engine.set_lyrics(
        serde_json::from_value(json!({
            "track":null, "state":"ready", "offsetMs":0, "choices":[],
            "layers":{"reading":false,"romanized":false,"translation":true},
            "doc":{"origin":{"kind":"user"},"sync":"word","credits":[],"lines":[{
                "startMs":0,"endMs":2000,"text":"Day breaks","voice":"main","ruby":[],
                "words":[{"startMs":0,"endMs":900,"from":0,"to":3}],"translation":"Le jour se lève"
            }]}
        }))
        .expect("original lyric"),
    );
    engine.set_playback(PlaybackSlice {
        position_ms: 450,
        duration_ms: 2000,
        ..PlaybackSlice::default()
    });
    shot(
        &format!("blocks/{name}"),
        size(px(480.), px(280.)),
        ThemeMode::Dark,
        |_, cx| {
            let ui = shared(engine, cx);
            cx.new(|_| Preview {
                ui,
                frame,
                tree: BlockTree::default(),
                instance: "tile",
            })
            .into()
        },
    );
}

#[test]
fn every_block_every_field() {
    struct Generated(std::path::PathBuf);
    impl Drop for Generated {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(format!("generated-block-{}.png", std::process::id()));
    let art = draw(size(px(96.), px(48.)), ThemeMode::Dark, |_, cx| {
        let ui = shared(engine(), cx);
        let frame = frame(json!({"kind":"grid","columns":2,"gap":0,"children":[
            {"kind":"space","fill":"accent"},{"kind":"space","fill":"positive"}]}));
        cx.new(|_| Preview {
            ui,
            frame,
            tree: BlockTree::default(),
            instance: "art",
        })
        .into()
    })
    .expect("test art");
    art.save(&path).expect("generated picture");
    let _cleanup = Generated(path.clone());
    let image = json!({"kind":"ready","path":path,"width":96,"height":48,"moving":false});
    picture(
        "pictures-and-lyrics",
        json!({"kind":"grid","columns":2,"gap":1,"children":[
        {"kind":"picture","art":image,"fit":"cover"}, {"kind":"picture","art":image,"fit":"contain"},
        {"kind":"lyric","color":"accent","lines":1,"translation":false},
        {"kind":"lyric","color":"positive","lines":3,"translation":true}]}),
    );
    let mut words = Vec::new();
    for (index, role) in ["display", "title", "body", "label", "mono", "numeral"]
        .into_iter()
        .enumerate()
    {
        let mut item = text(if role == "numeral" { "1 234" } else { "Frequency" });
        item["role"] = json!(role);
        item["color"] = json!(["accent", "ink", "positive"][index % 3]);
        item["align"] = json!(["start", "center", "end"][index % 3]);
        item["scale"] = json!(1.1);
        words.push(item);
    }
    picture(
        "type",
        json!({"kind":"column","gap":0.5,"align":"stretch","justify":"between","children":words}),
    );
    let icon = json!({"kind":"icon","name":"music-note","size":4,"color":"accent"});
    let bar = json!({"kind":"bar","track":"border","color":"accent","value":{"kind":"fixed","value":0.61}});
    picture(
        "layout",
        json!({"kind":"column","align":"stretch","justify":"start","pad":1,"gap":1,"children":[
        {"kind":"row","align":"center","justify":"between","gap":1,"h":6,"children":[
            {"kind":"cover","of":null,"size":6}, {"kind":"space","grow":1}, icon,
            {"kind":"emblem","size":6,"opacity":0.75}]},
        {"kind":"stack","h":8,"fill":"surfaceRaised","round":2,"children":[bar,icon]},
        {"kind":"grid","columns":3,"gap":1,"grow":1,"children":[
            {"kind":"scroll","children":[text("Scroll"),icon,icon,icon]},
            {"kind":"carousel","everyS":3,"children":[text("One"),text("Two")]},
            {"kind":"ring","size":9,"width":0.7,"color":"positive","track":"border",
              "value":{"kind":"fixed","value":0.72},"children":[icon]}]}]}),
    );
    let mut plots = Vec::new();
    for style in ["bars", "line", "heat"] {
        plots.push(json!({"kind":"chart","style":style,"values":[1,3,2,5,2,1,6,8,4,1],"color":"accent"}));
    }
    for style in au_ui_kit::visualizer::Kind::ALL {
        plots.push(json!({"kind":"spectrum","bars":12,"color":"positive","style":style.name()}));
    }
    picture("plots", json!({"kind":"grid","gap":1,"columns":3,"children":plots}));
    let mut controls = Vec::new();
    for look in ["filled", "soft", "plain"] {
        controls.push(json!({"kind":"button","icon":"play","text":"Play","look":look,"press":"play"}));
    }
    for kind in ["volume", "position", "pitch", "speed", "crossfade", "ambient"] {
        controls.push(json!({"kind":"slider","of":{"kind":kind,"sound":"rain"},"color":"accent"}));
    }
    for kind in ["muted", "shuffle", "repeat", "liked", "autoplay", "eq", "ambient"] {
        controls.push(json!({"kind":"toggle","of":{"kind":kind,"sound":"rain"},"icon":"heart","color":"positive"}));
    }
    controls.push(json!({"kind":"stars","value":3,"track":4}));
    picture(
        "controls",
        json!({"kind":"grid","gap":0.25,"columns":3,"children":controls}),
    );
}

#[gpui_kit::test]
fn live_values_move_between_frames(cx: &mut TestAppContext) {
    let play = PlaybackSlice {
        status: PlayStatus::Playing,
        position_ms: 1000,
        at_mono_ms: 10,
        duration_ms: 10_000,
        ..PlaybackSlice::default()
    };
    let values: Vec<_> = (0..61)
        .map(|i| blocks::live_number(Live::Progress, &play, 10 + i * 16))
        .collect();
    assert!(values.windows(2).all(|pair| pair[0] < pair[1]));
    assert!((values[60] - 0.196).abs() < 0.0001);
    let engine = engine();
    let mut moving = theme(ThemeMode::Dark);
    moving.reduce_motion = false;
    engine.set_theme(moving);
    engine.set_playback(play.clone());
    engine.set_mono_ms(10);
    let (preview, view) = open(
        cx,
        engine.clone(),
        frame(json!({
            "kind":"bar","value":{"kind":"live","value":"progress"},"color":"accent","track":"border"
        })),
    );
    // Advancing the executor clock also drives the initial theme transition.
    // Finish it first so we only count rebuilds caused by the playback clock.
    view.update(|_, cx| au_ui_kit::set_theme_paused(true, cx));
    paint(view);
    let builds = view.read(|cx| preview.read(cx).tree.builds());
    let sample = |view: &mut VisualTestContext| {
        view.update(|_, cx| {
            let tree = &preview.read(cx).tree;
            assert_eq!(tree.builds(), builds);
            let hit = tree.at(point(px(50.), px(80.))).expect("progress");
            hit.live
        })
    };
    // A monitor refresh before the shared timer fires must not rebuild a
    // cached bar. Its next paint uses playback time, not a fixed increment.
    engine.set_mono_ms(26);
    view.executor().advance_clock(Duration::from_millis(16));
    paint(view);
    assert_eq!(sample(view), Some((Live::Progress, values[0])));
    let mut previous = 16;
    for i in 1..=30 {
        view.run_until_parked();
        let elapsed = i * 1000 / 30;
        engine.set_mono_ms(10 + elapsed);
        view.executor().advance_clock(Duration::from_millis(elapsed - previous));
        paint(view);
        assert_eq!(
            sample(view),
            Some((Live::Progress, blocks::live_number(Live::Progress, &play, 10 + elapsed)))
        );
        previous = elapsed;
    }
    engine.set_playback(PlaybackSlice {
        position_ms: 7500,
        at_mono_ms: 1010,
        seek_sequence: 1,
        ..play.clone()
    });
    paint(view);
    assert_eq!(sample(view), Some((Live::Progress, 0.75)));
    let paused = PlaybackSlice {
        status: PlayStatus::Paused,
        ..play
    };
    assert_eq!(blocks::live_number(Live::Progress, &paused, 5000), 0.1);
}

#[gpui_kit::test]
fn timer_and_sign_fit_their_short_row(cx: &mut TestAppContext) {
    let mut timer = text("0:59");
    timer["role"] = json!("numeral");
    timer["grow"] = json!(1);
    let (preview, view) = open(
        cx,
        engine(),
        frame(json!({
            "kind":"row", "h":3, "gap":0, "align":"center", "justify":"start",
            "children":[timer, {"kind":"emblem","size":6}]
        })),
    );
    paint(view);
    view.update(|_, cx| {
        let tree = &preview.read(cx).tree;
        for x in [16., 296.] {
            let hit = tree.at(point(px(x), px(12.))).expect("row child");
            assert_eq!(hit.path.len(), 1);
            assert_eq!(hit.bounds.size.height, px(24.));
        }
    });
}

#[gpui_kit::test]
fn sliders_and_toggles_send_the_right_intents(cx: &mut TestAppContext) {
    let engine = engine();
    let (_, view) = open(
        cx,
        engine.clone(),
        frame(json!({"kind":"column","gap":0,"align":"stretch","justify":"start",
        "children":[{"kind":"slider","of":{"kind":"volume"},"h":6,"color":"accent"},
            {"kind":"toggle","of":{"kind":"muted"},"icon":"heart","color":"warning","h":6}]})),
    );
    let click = |view: &mut VisualTestContext, x, y| view.simulate_click(point(px(x), px(y)), Modifiers::none());
    click(view, 160., 24.);
    click(view, 160., 72.);
    paint(view);
    assert!(
        engine
            .intents()
            .iter()
            .any(|i| matches!(i,Intent::Playback(PlaybackIntent::SetVolume { value })
        if (*value-0.5).abs()<0.05))
    );
    assert!(
        engine
            .intents()
            .contains(&Intent::Playback(PlaybackIntent::SetMuted { on: true }))
    );
    let mut next = PlaybackSlice::default();
    next.dsp.muted = true;
    next.dsp.volume = 0.2;
    engine.set_playback(next);
    paint(view);
    click(view, 160., 72.);
    paint(view);
    assert!(
        engine
            .intents()
            .contains(&Intent::Playback(PlaybackIntent::SetMuted { on: false }))
    );
    engine.set_widgets(WidgetsSlice::default());
    paint(view);
    let before = engine.intents();
    click(view, 100., 24.);
    click(view, 160., 72.);
    paint(view);
    assert_eq!(before, engine.intents());
}

fn stage(cx: &mut TestAppContext, engine: Arc<FakeEngine>) -> &mut VisualTestContext {
    let (_, view) = cx.add_window_view(|window, cx| {
        let ui = shared(engine, cx);
        let mut reg = Registry::default();
        au_ui_home::register(&mut reg);
        reg.install(cx);
        Root::new(Registry::open(home(), &ui, window, cx), window, cx)
    });
    view.simulate_resize(size(px(1280.), px(720.)));
    paint(view);
    view
}

#[gpui_kit::test]
fn press_and_hold_send_their_ids(cx: &mut TestAppContext) {
    let engine = engine();
    let mut inner = text("Inner");
    inner["press"] = json!("tap");
    inner["hold"] = json!("details");
    engine.set_frame(
        "tile",
        frame(json!({"kind":"stack","press":"outer","children":[inner]})),
    );
    cx.update(|cx| {
        au_ui_kit::init(cx);
        au_ui_kit::set_theme(&engine.slices().theme.borrow(), cx);
    });
    let view = stage(cx, engine.clone());
    let at = point(px(160.), px(120.));
    view.simulate_click(at, Modifiers::none());
    view.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    view.executor().advance_clock(Duration::from_millis(550));
    view.run_until_parked();
    view.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    let presses: Vec<_> = engine
        .intents()
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::Widget(WidgetIntent::Press { instance, node }) if instance == "tile" => Some(node),
            _ => None,
        })
        .collect();
    assert_eq!(presses, ["tap", "details"]);
}

#[gpui_kit::test]
fn scroll_and_carousel(cx: &mut TestAppContext) {
    let mut children = Vec::new();
    for letter in ["One", "Two", "Three"] {
        let mut item = text(letter);
        item["h"] = json!(20);
        children.push(item);
    }
    let engine = engine();
    let mut moving = theme(ThemeMode::Dark);
    moving.reduce_motion = false;
    engine.set_theme(moving);
    engine.set_mono_ms(0);
    let (preview, view) = open(
        cx,
        engine.clone(),
        frame(json!({"kind":"row","align":"stretch","justify":"start","gap":0,
        "children":[{"kind":"scroll","w":20,"children":children},
            {"kind":"carousel","everyS":1,"w":20,"children":children}]})),
    );
    for (index, x) in [(1, 240.), (0, 40.)] {
        let at = point(px(x), px(40.));
        let page = |view: &mut VisualTestContext| {
            view.update(|_, cx| {
                let hit = preview.read(cx).tree.at(at).expect("visible page");
                assert_eq!(hit.path[0], index);
                hit.path[1]
            })
        };
        assert_eq!(page(view), 0);
        for (step, source) in [ScrollSource::Pointer, ScrollSource::Touch].into_iter().enumerate() {
            view.simulate_event(ScrollEvent {
                position: at,
                source,
                touch_phase: TouchPhase::Started,
                delta: ScrollDelta::Pixels(point(px(0.), px(-160.))),
                ..ScrollEvent::default()
            });
            paint(view);
            assert_eq!(page(view), step + 1);
            if index != 1 {
                continue;
            }
            // A pause with fingers still down is part of the same gesture.
            engine.set_mono_ms((step as u64 + 1) * 500);
            view.simulate_event(ScrollEvent {
                position: at,
                source,
                touch_phase: TouchPhase::Moved,
                delta: ScrollDelta::Pixels(point(px(0.), px(-160.))),
                ..ScrollEvent::default()
            });
            paint(view);
            assert_eq!(page(view), step + 1, "momentum must not advance again");
        }
        if index == 1 {
            for (dy, expected) in [(-80., 2), (80., 1), (80., 0), (80., 0)] {
                view.simulate_event(ScrollEvent {
                    position: at,
                    touch_phase: TouchPhase::Started,
                    delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                    ..ScrollEvent::default()
                });
                paint(view);
                assert_eq!(page(view), expected);
            }
            // Windows wheel events have no Started / Ended phases.
            for (time, lines, expected) in [(1100, -3., 1), (1120, -3., 1), (1400, -3., 2), (1450, 3., 1)] {
                engine.set_mono_ms(time);
                view.simulate_event(ScrollEvent {
                    position: at,
                    delta: ScrollDelta::Lines(point(0., lines)),
                    ..ScrollEvent::default()
                });
                paint(view);
                assert_eq!(page(view), expected);
            }
        }
        view.simulate_click(at, Modifiers::none());
        view.simulate_keystrokes("home");
        paint(view);
        assert_eq!(page(view), 0);
        if index == 1 {
            let _keys = view.update(|_, cx| {
                cx.intercept_keystrokes(|event, _, _| {
                    if matches!(event.keystroke.key.as_str(), "left" | "right") {
                        assert!(au_ui_kit::player_keys::control_owns_key(event));
                    }
                })
            });
            for (key, expected) in [("right", 1), ("left", 0)] {
                view.simulate_keystrokes(key);
                paint(view);
                assert_eq!(page(view), expected);
            }
        }
        view.simulate_mouse_move(at, None, Modifiers::none());
        paint(view);
        view.executor().advance_clock(Duration::from_secs(2));
        paint(view);
        assert_eq!(page(view), 0);
        if index == 1 {
            view.simulate_mouse_move(point(px(40.), px(40.)), None, Modifiers::none());
            paint(view);
            view.executor().advance_clock(Duration::from_millis(1100));
            paint(view);
            assert_eq!(page(view), 1);
        }
    }
}

#[test]
fn long_text_is_cut_with_an_ellipsis() {
    let mut item = text(&"A very long sentence ".repeat(20));
    item["w"] = json!(12);
    let mut multiline = item.clone();
    multiline["lines"] = json!(2);
    picture(
        "ellipsis",
        json!({"kind":"column","gap":1,"align":"start","justify":"center","children":[item,multiline]}),
    );
}

#[test]
fn right_to_left_text() {
    picture(
        "rtl",
        json!({"kind":"column","gap":1,"align":"stretch","justify":"center",
        "children":[text("أغنية المساء"),text("שלום עולם"),text("Tomorrow")]}),
    );
}

#[test]
fn unknown_block_is_empty_space() {
    let render = |root: Node| {
        draw(size(px(160.), px(80.)), ThemeMode::Dark, |_, cx| {
            let ui = shared(engine(), cx);
            cx.new(|_| Preview {
                ui,
                frame: WidgetFrame { root, revision: 1 },
                tree: BlockTree::default(),
                instance: "tile",
            })
            .into()
        })
        .expect("space")
    };
    let mut unknown = Node {
        block: Block::Space,
        ..Node::default()
    };
    unknown.common.label = Some("Invisible".into());
    assert_eq!(render(unknown), render(Node::default()));
}

#[gpui_kit::test]
fn accessibility_tree(cx: &mut TestAppContext) {
    let (_, view) = open(
        cx,
        engine(),
        frame(json!({"kind":"grid","columns":2,"gap":0,"children":[
        {"kind":"space","press":"p","label":"Queue"},{"kind":"space","hold":"h","label":"Options"},
        {"kind":"button","text":"Start","look":"plain","press":"go"},
        {"kind":"slider","of":{"kind":"volume"},"color":"accent","label":"Gain"}]})),
    );
    view.simulate_accessibility_activation();
    paint(view);
    view.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let tree = view
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility tree");
    let tree: Value = serde_json::from_str(&tree).expect("nodes");
    let nodes = tree["nodes"].as_object().expect("nodes");
    for name in ["Queue", "Options", "Start", "Gain"] {
        assert!(nodes.values().any(|n| n["aria"]["label"] == name), "{name}: {nodes:?}");
    }
}

#[gpui_kit::test]
fn moving_art_leaves_actions_in_their_new_slots(cx: &mut TestAppContext) {
    let queue = |a: &str, b: &str| {
        frame(json!({
            "kind":"grid","columns":2,"gap":0,
            "children":[
                {"kind":"stack","key":a,"press":a,"children":[text(a)]},
                {"kind":"stack","key":b,"press":b,"children":[text(b)]}
            ]
        }))
    };
    let engine = engine();
    let mut moving = theme(ThemeMode::Dark);
    moving.reduce_motion = false;
    engine.set_theme(moving);
    let (preview, view) = open(cx, engine, queue("one", "two"));
    // The colours fade in first, and a new colour is a reason to build again.
    for _ in 0..4 {
        view.executor().advance_clock(Duration::from_millis(500));
        paint(view);
    }
    for (a, b) in [("two", "three"), ("one", "two"), ("new", "list")] {
        view.update(|_, cx| replace(&preview, queue(a, b), cx));
        paint(view);
        let builds = view.update(|_, cx| preview.read(cx).tree.builds());
        paint(view);
        view.executor().advance_clock(Duration::from_millis(75));
        paint(view);
        view.update(|_, cx| {
            let tree = &preview.read(cx).tree;
            assert_eq!(tree.action(point(px(80.), px(80.)), false), Some(a));
            assert_eq!(tree.action(point(px(240.), px(80.)), false), Some(b));
            assert_eq!(tree.builds(), builds);
        });
    }
}

#[gpui_kit::test]
fn only_changed_blocks_are_built_again(cx: &mut TestAppContext) {
    let (preview, view) = open(
        cx,
        engine(),
        frame(json!({"kind":"grid","columns":2,"gap":0,
        "children":[text("First"),text("Last")]})),
    );
    let before = view.update(|_, cx| preview.read(cx).tree.builds());
    view.update(|_, cx| {
        preview.update(cx, |body, cx| {
            body.frame = frame(json!({"kind":"grid","columns":2,"gap":0,"children":[text("Changed"),text("Last")]}));
            body.frame.revision += 1;
            cx.notify();
        })
    });
    paint(view);
    view.update(|_, cx| {
        let tree = &preview.read(cx).tree;
        assert_eq!(tree.builds() - before, 2);
        let hit = tree.at(point(px(240.), px(60.))).expect("unchanged cell");
        assert_eq!(hit.path, [1]);
        assert_eq!(hit.node, &frame(text("Last")).root);
    });
}

#[gpui_kit::test]
fn another_instance_keeps_its_frame(cx: &mut TestAppContext) {
    struct Pair([Entity<Preview>; 2]);
    impl Render for Pair {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().flex().children(
                self.0
                    .iter()
                    .map(|tile| tile.clone().cached(StyleRefinement::default().w(px(160.)).h(px(160.)))),
            )
        }
    }
    let engine = engine();
    engine.set_frame("left", frame(text("Left")));
    engine.set_frame("right", frame(text("Right")));
    cx.update(|cx| {
        au_ui_kit::init(cx);
        au_ui_kit::set_theme(&engine.slices().theme.borrow(), cx);
    });
    let (pair, view) = cx.add_window_view(|_, cx| {
        let ui = shared(engine.clone(), cx);
        Pair(["left", "right"].map(|instance| {
            let mut frames = engine.frame(instance);
            let first = frames.borrow_and_update().as_ref().clone();
            cx.new(|cx| {
                au_ui_kit::follow(&frames, cx, |tile: &mut Preview, frame, _| {
                    tile.frame = frame.as_ref().clone()
                });
                Preview {
                    ui: ui.clone(),
                    frame: first,
                    tree: BlockTree::default(),
                    instance,
                }
            })
        }))
    });
    view.simulate_resize(size(px(320.), px(160.)));
    paint(view);
    let mut next = frame(text("Updated"));
    next.revision += 1;
    engine.set_frame("left", next);
    paint(view);
    view.update(|_, cx| {
        let [left, right] = &pair.read(cx).0;
        assert_eq!(left.read(cx).tree.builds(), 2);
        assert_eq!(right.read(cx).tree.builds(), 1);
        assert_eq!(right.read(cx).frame, frame(text("Right")));
    });
}

fn covers(engine: &FakeEngine) {
    let colours = [
        [211, 52, 34],
        [223, 118, 37],
        [236, 185, 51],
        [130, 181, 69],
        [29, 168, 147],
        [39, 116, 202],
        [114, 70, 185],
        [191, 60, 135],
    ];
    for (i, [r, g, b]) in colours.into_iter().enumerate() {
        let id = CoverId(i as i64 + 1);
        let art = image::RgbaImage::from_fn(64, 64, |x, y| {
            if (x + y).abs_diff(48) < 4 {
                image::Rgba([250, 240, 225, 255])
            } else {
                image::Rgba([r, g, b, 255])
            }
        });
        let mut png = std::io::Cursor::new(Vec::new());
        art.write_to(&mut png, image::ImageFormat::Png).expect("cover PNG");
        for px in [64, 128, 256, 512] {
            engine.answer(
                Query::Cover { id, px },
                QueryResult::Cover(CoverData::Bytes(png.get_ref().clone())),
            );
        }
    }
}

fn row(middle: Value) -> WidgetFrame {
    let side = json!({"kind":"space","w":8,"h":8,"fill":"surface"});
    frame(json!({"kind":"row","gap":0,"align":"center","justify":"center","children":[side,middle,side]}))
}

fn replace(preview: &Entity<Preview>, next: WidgetFrame, cx: &mut App) {
    preview.update(cx, |body, cx| {
        body.frame = next;
        cx.notify();
    });
}

fn neighbours(preview: &Entity<Preview>, cx: &App) -> [gpui_kit::Bounds<gpui_kit::Pixels>; 2] {
    let tree = &preview.read(cx).tree;
    [72., 248.].map(|x| tree.at(point(px(x), px(80.))).expect("neighbour").bounds)
}

#[gpui_kit::test]
fn shifted_blocks_overlap_and_keep_their_neighbours(cx: &mut TestAppContext) {
    let engine = engine();
    let mut middle = json!({"kind":"space","w":8,"h":8,"fill":"danger","press":"moved"});
    let (preview, view) = open(cx, engine.clone(), row(middle.clone()));
    let before = view.update(|_, cx| neighbours(&preview, cx));
    middle["dx"] = json!(-4);
    middle["dy"] = json!(2);
    engine.set_frame("tile", row(middle.clone()));
    view.update(|_, cx| replace(&preview, row(middle), cx));
    paint(view);
    view.update(|_, cx| {
        assert_eq!(neighbours(&preview, cx), before);
        let tree = &preview.read(cx).tree;
        let overlap = point(px(108.), px(80.));
        assert_eq!(
            tree.at(overlap).expect("moved block").bounds.origin,
            point(px(96.), px(64.))
        );
        assert_eq!(tree.action(overlap, false), Some("moved"));
        assert_eq!(tree.action(point(px(150.), px(122.)), false), Some("moved"));
        assert_eq!(tree.action(point(px(180.), px(56.)), false), None);
    });

    // Exercise the stage's dispatcher on the half painted over the first neighbour.
    let view = stage(cx, engine.clone());
    let overlap = view.update(|window, cx| {
        let colour = au_ui_kit::Tokens::get(cx).danger;
        let drawn = window
            .painted_quads()
            .iter()
            .find(|q| q.background.as_solid() == Some(colour))
            .expect("moved drawing")
            .bounds;
        let scale = window.scale_factor();
        point(
            px((drawn.origin.x.0 + drawn.size.width.0 * 0.25) / scale),
            px(drawn.center().y.0 / scale),
        )
    });
    view.simulate_click(overlap, Modifiers::none());
    assert!(engine.intents().contains(&Intent::Widget(WidgetIntent::Press {
        instance: "tile".into(),
        node: "moved".into(),
    })));
}

#[gpui_kit::test]
fn turned_cover_keeps_its_slot(cx: &mut TestAppContext) {
    let fake = engine();
    covers(&fake);
    let mut middle = json!({"kind":"cover","of":1,"size":8});
    let (preview, view) = open(cx, fake, row(middle.clone()));
    paint(view);
    let before = view.update(|_, cx| neighbours(&preview, cx));
    middle["turn"] = json!(30);
    view.update(|_, cx| replace(&preview, row(middle), cx));
    paint(view);
    view.update(|_, cx| assert_eq!(neighbours(&preview, cx), before));

    // A real raster checks both the decoded colour and the margin beyond the
    // square. The upper left corner swings above the slot on a clockwise turn.
    let render = |turn| {
        let engine = engine();
        covers(&engine);
        let frame = row(json!({"kind":"cover","of":1,"size":8,"turn":turn}));
        draw(size(px(320.), px(160.)), ThemeMode::Dark, |_, cx| {
            let ui = shared(engine, cx);
            cx.new(|_| Preview {
                ui,
                frame,
                tree: BlockTree::default(),
                instance: "tile",
            })
            .into()
        })
        .expect("cover drawing")
    };
    let straight = render(0);
    let turned = render(30);
    let red = |pixel: &image::Rgba<u8>| pixel.0[0] > 170 && pixel.0[2] < 80;
    assert!(red(straight.get_pixel(160, 80)));
    assert!(!red(straight.get_pixel(151, 44)));
    assert!(red(turned.get_pixel(151, 44)));
    assert!(!red(turned.get_pixel(168, 44)));
}

#[gpui_kit::test]
fn lift_follows_pointer_and_focus(cx: &mut TestAppContext) {
    let root = frame(
        json!({"kind":"row","align":"center","justify":"center","gap":0,"children":[
        {"kind":"space","w":8,"h":8,"lift":2,"press":"first","fill":"accent"},
        {"kind":"space","w":8,"h":8,"press":"next"}]}),
    );
    let (preview, view) = open(cx, engine(), root);
    let top = |view: &mut VisualTestContext| {
        paint(view);
        view.update(|_, cx| {
            let hit = preview.read(cx).tree.at(point(px(120.), px(72.))).expect("first");
            assert_eq!(hit.path, [0]);
            hit.bounds.origin.y
        })
    };
    assert_eq!(top(view), px(48.));
    for y in [80., 111., 110., 111., 33.] {
        view.simulate_mouse_move(point(px(120.), px(y)), None, Modifiers::none());
        assert_eq!(top(view), px(32.));
    }
    view.simulate_mouse_move(point(px(300.), px(80.)), None, Modifiers::none());
    assert_eq!(top(view), px(48.));
    for expected in [32., 48.] {
        view.simulate_keystrokes("tab");
        assert_eq!(top(view), px(expected));
    }
}

fn luminance(ink: Hsla) -> f32 {
    let rgb = ink.to_rgb();
    let linear = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
}

#[gpui_kit::test]
fn cover_colours_arrive_later(cx: &mut TestAppContext) {
    let engine = engine();
    covers(&engine);
    let bare = frame(json!({"kind":"grid","columns":2,"gap":0,"children":[
        {"kind":"space","fill":"surfaceRaised"},{"kind":"space","fill":"ink"}]}));
    let (preview, view) = open(cx, engine, bare);
    let colours = |window: &Window| {
        [0., 160.].map(|x| {
            window
                .painted_quads()
                .iter()
                .find_map(|q| {
                    let scale = window.scale_factor();
                    (q.bounds.origin.x.0 == x * scale && q.bounds.size.width.0 == 160. * scale)
                        .then(|| q.background.as_solid())
                        .flatten()
                })
                .expect("painted half")
        })
    };
    let fallback = view.update(|window, cx| {
        let expected = colours(window);
        let root = frame(json!({"kind":"grid","columns":2,"gap":0,"children":[
            {"kind":"space","fill":"cover:1"},{"kind":"space","fill":"coverInk:1"}]}));
        replace(&preview, root, cx);
        window.refresh();
        window.draw(cx).clear(cx);
        let first = colours(window);
        assert_eq!(first, expected);
        first
    });
    paint(view);
    let [main, ink] = view.update(|window, _| colours(window));
    assert_ne!(fallback[0], main);
    assert!(main.to_rgb().r > main.to_rgb().b);
    assert!((0.28..=0.62).contains(&main.l));
    let (a, b) = (luminance(main), luminance(ink));
    assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
}

#[test]
fn hand() {
    let cards: Vec<_> = [-14, -7, 0, 7, 14]
        .into_iter()
        .enumerate()
        .map(|(i, turn)| {
            json!({"kind":"cover","of":i+1,"size":14,"turn":turn,"dx":(i as i32-2)*4,
            "dy":if i == 0 || i == 4 { 1.5 } else { 0. }})
        })
        .collect();
    let swatches: Vec<_> = (1..=8)
        .map(|id| json!({"kind":"space","w":1.75,"h":14,"round":0.875,"fill":format!("cover:{id}")}))
        .collect();
    picture(
        "hand",
        json!({"kind":"row","align":"center","justify":"center","gap":1,"children":[
            {"kind":"stack","w":34,"h":24,"children":cards},
            {"kind":"row","gap":0.75,"align":"center","justify":"center","children":swatches}
        ]}),
    );
}

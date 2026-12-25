//! Block layout, slice updates and input, including the stage's actual gesture dispatcher.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{
    EngineApi as _, Intent, PlayStatus, PlaybackIntent, PlaybackSlice, WidgetIntent, WidgetsSlice,
};
use au_contracts::theme::ThemeMode;
use au_contracts::widget::{Block, Live, Node, WidgetFrame};
use au_testkit::FakeEngine;
use au_ui_home::blocks::{self, BlockCx, BlockTree};
use au_ui_kit::testing::{draw, shot, theme};
use au_ui_kit::{Nav, Registry, UiCx, home};
use gpui_kit::component::Root;
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement as _, Render,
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
            .find(|skin| skin.emblems.contains_key("queues"))
            .expect("skin with a queue emblem"),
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
    for (i, expected) in values.into_iter().enumerate() {
        engine.set_mono_ms(10 + i as u64 * 16);
        paint(view);
        view.update(|_, cx| {
            let tree = &preview.read(cx).tree;
            assert_eq!(tree.builds(), 1);
            let hit = tree.at(point(px(50.), px(80.))).expect("progress");
            assert_eq!(hit.live, Some((Live::Progress, expected)));
        });
    }
    let paused = PlaybackSlice {
        status: PlayStatus::Paused,
        ..play
    };
    assert_eq!(blocks::live_number(Live::Progress, &paused, 5000), 0.1);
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
    let (_, view) = cx.add_window_view(|window, cx| {
        let ui = shared(engine.clone(), cx);
        let mut reg = Registry::default();
        au_ui_home::register(&mut reg);
        reg.install(cx);
        Root::new(Registry::open(home(), &ui, window, cx), window, cx)
    });
    view.simulate_resize(size(px(1280.), px(720.)));
    paint(view);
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
    let (preview, view) = open(
        cx,
        engine,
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
        }
        view.simulate_click(at, Modifiers::none());
        view.simulate_keystrokes("home");
        paint(view);
        assert_eq!(page(view), 0);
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

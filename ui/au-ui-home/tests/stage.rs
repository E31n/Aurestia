//! Stage geometry, lifecycle, input, motion and rendering through the public Home route.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod pictures;
mod support;

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{EngineApi as _, HomeIntent, Intent, WidgetIntent};
use au_contracts::home::{Entrance, HomeDoc, Variant};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_contracts::widget::{Block, WidgetFrame};
use au_testkit::FakeEngine;
use au_ui_home::{Hit, StageArea, Tempo};
use au_ui_kit::{Registry, UiCx, home, set_theme, t};
use gpui_kit::component::Root;
use gpui_kit::{
    Bounds, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, ScrollDelta, ScrollEvent, TestAppContext, TouchEvent,
    TouchId, TouchPhase, VisualTestContext, WindowVisibility, point, px, size,
};
use serde_json::{Value, json};
use support::{engine, fixture, page, words};

fn pair() -> HomeDoc {
    serde_json::from_value(json!({
        "id":"two", "layouts":{"landscape":{"tiles":[
            {"id":"b", "widget":"library", "rect":[40,10,24,16], "actions":{"tap":{"name":"second"}}},
            {"id":"a", "widget":"queues", "rect":[10,10,24,16], "actions":{
                "tap":{"name":"first","args":{"key":8},"grants":[]}, "hold":{"name":"hold"},
                "double":{"name":"twice"}, "scrollUp":{"name":"up"}, "scrollDown":{"name":"down"}
            }}
        ]}}
    }))
    .expect("two tiles in reverse reading order")
}

fn paint(cx: &mut VisualTestContext) -> usize {
    cx.run_until_parked();
    cx.update(|window, cx| {
        let count = window.simulate_next_frame(cx);
        window.refresh();
        window.draw(cx).clear(cx);
        count
    })
}

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>) -> (UiCx, &mut VisualTestContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&engine.slices().theme.borrow(), cx);
    });
    let mut shared = None;
    let (_, view) = cx.add_window_view(|window, cx| {
        let (ui, lobby) = page(au_ui_kit::home(), engine, window, cx);
        shared = Some(ui);
        Root::new(lobby, window, cx)
    });
    view.simulate_resize(size(px(1280.), px(720.)));
    paint(view);
    (shared.expect("Home opened"), view)
}

fn nodes(view: &mut VisualTestContext) -> Vec<Value> {
    view.simulate_accessibility_activation();
    paint(view);
    let json = view.update(|window, _| window.debug_a11y_tree_json()).expect("tree");
    let tree: Value = serde_json::from_str(&json).expect("JSON");
    tree["nodes"]
        .as_object()
        .expect("nodes")
        .values()
        .map(|n| n["aria"].clone())
        .collect()
}

fn actions(engine: &FakeEngine) -> Vec<String> {
    engine
        .intents()
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::Home(HomeIntent::Act { action }) => Some(action.name),
            Intent::Widget(WidgetIntent::Press { node, .. }) => Some(node),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
fn actions_reach_the_app(cx: &mut TestAppContext) {
    let engine = engine(fixture(pair()));
    let (_, view) = open(cx, engine.clone());
    let position = point(px(160.), px(140.));
    view.simulate_click(position, Modifiers::none());
    view.executor().advance_clock(Duration::from_millis(600));
    view.run_until_parked();
    assert!(
        engine
            .intents()
            .iter()
            .any(|i| matches!(i, Intent::Home(HomeIntent::Act {action})
        if action.args["key"] == 8 && action.grants.as_deref() == Some(&[])))
    );
    view.simulate_click(position, Modifiers::none());
    view.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        click_count: 2,
        modifiers: Modifiers::none(),
        first_mouse: false,
    });
    view.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        click_count: 2,
        modifiers: Modifiers::none(),
    });
    view.simulate_mouse_down(position, MouseButton::Left, Modifiers::none());
    view.executor().advance_clock(Duration::from_millis(650));
    view.simulate_mouse_up(position, MouseButton::Left, Modifiers::none());
    for dy in [1., -1.] {
        view.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(0., dy)),
            ..ScrollEvent::default()
        });
    }
    assert_eq!(actions(&engine), ["first", "twice", "hold", "up", "down"]);
    let mut frame = words("Container");
    let mut inner = words("Inside").root;
    inner.common.press = Some("inner".into());
    inner.common.hold = Some("long".into());
    frame.root.block = Block::Stack { children: vec![inner] };
    engine.set_frame("a", frame);
    paint(view);
    view.simulate_click(position, Modifiers::none());
    view.simulate_mouse_down(position, MouseButton::Left, Modifiers::none());
    view.executor().advance_clock(Duration::from_millis(650));
    view.simulate_mouse_up(position, MouseButton::Left, Modifiers::none());
    assert_eq!(
        actions(&engine),
        ["first", "twice", "hold", "up", "down", "inner", "long"]
    );
}

#[gpui_kit::test]
fn right_click_prefers_hold_and_falls_back_to_the_menu(cx: &mut TestAppContext) {
    let engine = engine(fixture(pair()));
    let (_, view) = open(cx, engine.clone());
    for (x, menu) in [(160., false), (380., true)] {
        let at = point(px(x), px(140.));
        view.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        view.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        paint(view);
        assert_eq!(actions(&engine), ["hold"]);
        assert_eq!(view.debug_bounds("menu-edit").is_some(), menu);
    }
}

#[gpui_kit::test]
fn keyboard_walks_tiles(cx: &mut TestAppContext) {
    let engine = engine(fixture(pair()));
    let (_, view) = open(cx, engine.clone());
    let tree = nodes(view);
    for label in ["queues", "library"] {
        assert!(
            tree.iter().any(|n| n["role"] == "Button" && n["label"] == label),
            "{tree:?}"
        );
    }
    for key in ["tab", "enter", "shift-enter", "tab", "enter"] {
        if key == "tab" {
            // What Tab does in the shell, which always has something in focus.
            view.update(|window, cx| window.focus_next(cx));
        } else {
            view.simulate_keystrokes(key);
        }
        paint(view);
    }
    assert_eq!(actions(&engine), ["first", "hold", "second"]);
}

#[gpui_kit::test]
fn an_unavailable_decorative_character_does_not_block_a_tile(cx: &mut TestAppContext) {
    let mut doc = pair();
    doc.hero = Some(serde_json::from_value(json!({"art":{"kind":"builtin","id":"missing"}})).expect("hero"));
    doc.layouts.landscape.hero_index = 2;
    doc.layouts.landscape.tiles[0].rect.x = 70.;
    let engine = engine(fixture(doc));
    let (_, view) = open(cx, engine.clone());
    view.simulate_click(point(px(640.), px(140.)), Modifiers::none());
    assert_eq!(actions(&engine), ["second"]);
}

#[gpui_kit::test]
fn missing_widget_is_a_quiet_tile(cx: &mut TestAppContext) {
    let engine = engine(fixture(pair()));
    engine.set_frame("a", WidgetFrame::default());
    let (_, view) = open(cx, engine.clone());
    let label = t!("stage.missing", name = "queues");
    assert!(nodes(view).iter().any(|n| n["label"].as_str() == Some(label.as_ref())));
    engine.set_frame("a", words("Back again"));
    assert!(nodes(view).iter().any(|n| n["label"] == "Back again"));
}

#[gpui_kit::test]
fn hidden_tiles_come_back(cx: &mut TestAppContext) {
    let engine = engine(fixture(pair()));
    let (ui, view) = open(cx, engine.clone());
    for restore in 0..3 {
        view.update(|_, cx| Registry::run("home.hideTiles", None, &ui, cx).expect("command"));
        assert!(!nodes(view).iter().any(|n| n["label"] == "library"));
        match restore {
            0 => view.simulate_click(point(px(340.), px(120.)), Modifiers::none()),
            1 => view.simulate_keystrokes("x"),
            _ => {
                view.update(|_, cx| {
                    ui.nav.go(
                        Route {
                            kind: RouteKind::Albums,
                            id: None,
                            text: None,
                        },
                        cx,
                    )
                });
                paint(view);
                view.update(|_, cx| ui.nav.back(cx));
            }
        }
        assert!(nodes(view).iter().any(|n| n["label"] == "library"));
    }
    assert!(actions(&engine).is_empty());
    assert!(
        engine
            .intents()
            .iter()
            .any(|i| matches!(i, Intent::Widget(WidgetIntent::Unmount {instance}) if instance == "a"))
    );
    view.update(|_, cx| assert_eq!(ui.nav.current(cx), home()));
}

#[gpui_kit::test]
fn units_inside_a_tile(cx: &mut TestAppContext) {
    let mut doc = pair();
    for (tile, x) in doc.layouts.landscape.tiles.iter_mut().zip([20., 10.]) {
        tile.rect.x = x;
        tile.rect.w = 6.;
        tile.rect.h = 5.;
    }
    let slice = fixture(doc);
    let bounds = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(320.), px(180.)),
    };
    let area = StageArea::new(&slice, bounds);
    let hit = |x, touch| area.hit(point(px(x), px(24.)), touch);
    assert!(matches!(hit(35., true), Some(Hit::Tile { id: "a", .. })));
    assert!(matches!(hit(37., true), Some(Hit::Tile { id: "b", .. })));
    assert_eq!(hit(37., false), Some(Hit::Scene));
    assert!(matches!(hit(5., true), Some(Hit::Tile { id: "a", .. })));
    assert!(matches!(hit(40., true), Some(Hit::Tile { id: "b", .. })));
    let engine = engine(slice);
    let (_, view) = open(cx, engine.clone());
    view.simulate_resize(bounds.size);
    paint(view);
    assert!(engine.intents().iter().any(|i| matches!(i,
        Intent::Widget(WidgetIntent::Mount {instance, width, height, ..})
        if instance == "a" && *width == 2. && *height == 1.7)));
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        view.simulate_event(TouchEvent {
            id: TouchId(1),
            phase,
            position: point(px(37.), px(24.)),
            predicted_position: None,
            force: None,
        });
    }
    assert_eq!(actions(&engine), ["second"]);
}

fn moving() -> Arc<FakeEngine> {
    let mut slice = fixture(pair());
    let skin = Arc::make_mut(&mut slice.skin);
    skin.motion.entrance = Entrance::None;
    // The built-in skin is calm. Others may bring drawings that move.
    let layers = json!([{"path":"M10 10H90V90H10Z","color":"accent","motion":"spin","by":360,"beats":8}]);
    skin.emblems.insert(
        "queues".into(),
        serde_json::from_value(json!({"layers":layers})).expect("emblem"),
    );
    skin.ornaments.insert(
        Variant::Tile,
        serde_json::from_value(json!([{"layers":layers,"at":{"x":"left","y":"top"},"size":[4,4]}])).expect("ornament"),
    );
    let engine = engine(slice);
    let mut theme = au_ui_kit::testing::theme(ThemeMode::Dark);
    theme.reduce_motion = false;
    engine.set_theme(theme);
    engine
}

#[gpui_kit::test]
fn ornaments_and_emblems_move(cx: &mut TestAppContext) {
    let engine = moving();
    let skin = engine.slices().home.borrow().skin.clone();
    let tempo = Tempo::new(true, false, false, 1., 120.);
    for layers in [
        &skin.emblems["queues"].layers,
        &skin
            .ornaments
            .values()
            .flatten()
            .find(|o| o.layers.iter().any(|l| tempo.animation(l, 100.).is_some()))
            .expect("moving ornament")
            .layers,
    ] {
        assert!(layers.iter().any(|l| tempo.animation(l, 100.).is_some()));
    }
    let (_, view) = open(cx, engine.clone());
    let tree = nodes(view);
    assert_eq!(tree.iter().filter(|n| n["role"] == "Button").count(), 2);
    assert!(!tree.iter().any(|n| n["role"] == "Image"));
    // Let the initial background decode and viewport resize settle before
    // checking that the compositor runs the ornaments without a redraw loop.
    view.executor().advance_clock(Duration::from_millis(600));
    paint(view);
    // A timed sprite is presented by the compositor. No ongoing view callback is needed.
    assert_eq!(paint(view), 0);
    assert_eq!(paint(view), 0);
    view.simulate_click(point(px(324.), px(84.)), Modifiers::none());
    assert_eq!(actions(&engine), ["second"]);
}

#[gpui_kit::test]
fn quiet_when_nobody_looks(cx: &mut TestAppContext) {
    assert_eq!(Tempo::new(true, false, false, 1., 120.).fps(), Some(30));
    assert_eq!(Tempo::new(true, false, false, 0., 120.).fps(), None);
    assert_eq!(Tempo::new(false, false, true, 1., 120.).fps(), None);
    let (_, view) = open(cx, moving());
    view.simulate_visibility_change(WindowVisibility::Hidden);
    paint(view);
    assert_eq!(paint(view), 0);
}

#[gpui_kit::test]
fn reduced_motion_is_still(cx: &mut TestAppContext) {
    let tempo = Tempo::new(true, true, true, 1., 120.);
    assert_eq!(tempo.fps(), None);
    let engine = engine(fixture(pair()));
    let turning = serde_json::from_value(json!({"path":"M0 0H9V9Z","motion":"spin","by":360})).expect("layer");
    assert!(tempo.animation(&turning, 100.).is_none());
    let (_, view) = open(cx, engine);
    assert_eq!(paint(view), 0);
}

#[gpui_kit::test]
fn no_document_invites_browsing(cx: &mut TestAppContext) {
    let engine = engine(Default::default());
    let (_, view) = open(cx, engine.clone());
    let label = t!("stage.browse");
    assert!(
        nodes(view)
            .iter()
            .any(|node| node["role"] == "Button" && node["label"].as_str() == Some(label.as_ref()))
    );
    assert!(engine.intents().is_empty());
}

#[test]
fn drag_preview_preserves_document_order() {
    let mut doc = pair();
    doc.hero = support::document().hero;
    let slice = fixture(doc);
    let bounds = Bounds {
        origin: point(px(40.), px(30.)),
        size: size(px(1280.), px(720.)),
    };
    let mut area = StageArea::new(&slice, bounds);
    let center = bounds.center();
    assert_eq!(area.hit(center, false), Some(Hit::Character));
    let old = area.tiles[1].bounds;
    let preview = Bounds::centered_at(center, old.size);
    area.place("a", preview);
    area.place("b", preview);
    assert!(matches!(area.hit(center, false), Some(Hit::Tile { id: "a", .. })));
    assert_ne!(area.hit(old.center(), false), area.hit(center, false));
    assert_eq!(StageArea::new(&slice, bounds).tiles[1].bounds, old);
    assert_eq!(area.hit(point(px(0.), px(0.)), false), None);
}

#[test]
fn zoomed_tiles_grow_from_their_edge_and_never_collide() {
    let doc: HomeDoc = serde_json::from_value(json!({"id":"zoom", "layouts":{"landscape":{"tiles":[
        {"id":"left","widget":"clock","rect":[5,5,30,14]},
        {"id":"right","widget":"queues","rect":[95,30,30,30]},
        {"id":"beside","widget":"mixes","rect":[127,30,28,30]}
    ]}}}))
    .expect("lobby");
    let bounds = Bounds {
        origin: point(px(56.), px(48.)),
        size: size(px(1600.), px(900.)),
    };
    let area = |zoom: f32| StageArea::new(&fixture(doc.clone()), bounds).zoomed(zoom);
    let (plain, large, small, huge) = (area(1.), area(1.25), area(0.8), area(3.));
    assert_eq!(large.solved.unit, plain.solved.unit);
    assert_eq!(huge.solved.unit, plain.solved.unit);
    assert_eq!(large.tiles[0].bounds, plain.tiles[0].bounds);
    assert!(!huge.tiles[0].bounds.intersects(&huge.tiles[1].bounds));
    assert_eq!(small.tiles[0].bounds.origin, bounds.origin + point(px(40.), px(130.)));
    assert_eq!(small.tiles[2].bounds.right(), bounds.right() - px(40.));
    assert_eq!(small.tiles[2].bounds.origin.x - small.tiles[1].bounds.right(), px(16.));
}

#[test]
fn zoom_stops_at_the_first_margin_or_gap() {
    let mut doc = pair();
    let tiles = &mut doc.layouts.landscape.tiles;
    for (tile, y) in tiles.iter_mut().zip([25., 50.]) {
        tile.rect.x = 5.;
        tile.rect.y = y;
        tile.rect.h = 15.;
    }
    let bounds = Bounds {
        origin: point(px(56.), px(48.)),
        size: size(px(1600.), px(900.)),
    };
    let area = StageArea::new(&fixture(doc.clone()), bounds);
    let large = area.clone().zoomed(1.25);
    assert_eq!(large.solved.unit, 12.5);
    assert_eq!(large.tiles[0].bounds.origin, bounds.origin + point(px(62.5), px(200.)));
    assert_eq!(
        large.tiles[1].bounds.origin.y - large.tiles[0].bounds.bottom(),
        px(125.)
    );
    let limit = area.zoomed(3.);
    assert_eq!(limit.solved.unit, 20.);
    assert_eq!(limit.tiles[0].bounds.origin.y, bounds.origin.y + px(50.));
    assert_eq!(limit.tiles[1].bounds.bottom(), bounds.bottom() - px(50.));

    doc.layouts.landscape.tiles[1].rect.x = 131.;
    doc.layouts.landscape.tiles[1].rect.y = 25.;
    let opposite = StageArea::new(&fixture(doc), bounds).zoomed(1.25);
    assert_eq!(opposite.solved.unit, 10., "the gap across the middle would shrink");
}

fn margin(rect: Bounds<gpui_kit::Pixels>, stage: Bounds<gpui_kit::Pixels>) -> f32 {
    (rect.origin.x - stage.origin.x)
        .min(stage.right() - rect.right())
        .min(rect.origin.y - stage.origin.y)
        .min(stage.bottom() - rect.bottom())
        .as_f32()
}

fn check_zoom(base: &StageArea, zoom: f32) {
    let scaled = base.clone().zoomed(zoom);
    let factor = scaled.solved.unit / base.solved.unit;
    if zoom < 1. {
        assert!((factor - zoom).abs() < 0.0001);
    } else {
        assert!((1.0..=zoom + 0.0001).contains(&factor));
    }
    assert_eq!(base.tiles.len(), scaled.tiles.len());
    let anchor_x = |i: usize| {
        let tile = &base.tiles[i];
        let block = base
            .tiles
            .iter()
            .filter(|t| t.block == tile.block)
            .fold(tile.bounds, |rect, t| rect.union(&t.bounds));
        let offset = (block.center().x - base.bounds.center().x).as_f32();
        if offset.abs() <= base.bounds.size.width.as_f32() * 0.05 {
            base.bounds.center().x
        } else if offset < 0. {
            base.bounds.origin.x
        } else {
            base.bounds.right()
        }
    };
    for (i, original) in base.tiles.iter().enumerate() {
        let a = original.bounds;
        let b = scaled.tiles[i].bounds;
        assert!((b.size.width - a.size.width * factor).abs() < px(0.01));
        assert!((b.size.height - a.size.height * factor).abs() < px(0.01));
        assert!(margin(b, base.bounds) + 0.01 >= margin(a, base.bounds) * factor.min(1.));
        let center = base.bounds.center().y;
        assert!((b.origin.y - center - (a.origin.y - center) * factor).abs() < px(0.01));
        for j in 0..i {
            let c = base.tiles[j].bounds;
            let d = scaled.tiles[j].bounds;
            let dy = (a.origin.y - c.bottom()).max(c.origin.y - a.bottom());
            let next_y = (b.origin.y - d.bottom()).max(d.origin.y - b.bottom());
            assert!((next_y - dy * factor).abs() < px(0.01));
            if zoom < 1. {
                // Between different anchors the space in the middle opens up as well.
                let shift = (anchor_x(i) - anchor_x(j)) * (1. - factor);
                let expected = (a.origin.x - c.right()) * factor + shift;
                assert!((b.origin.x - d.right() - expected).abs() < px(0.01));
            } else {
                let dx = (a.origin.x - c.right()).max(c.origin.x - a.right());
                let next_x = (b.origin.x - d.right()).max(d.origin.x - b.right());
                let gap = |x: gpui_kit::Pixels, y: gpui_kit::Pixels| x.as_f32().max(0.).hypot(y.as_f32().max(0.));
                assert!(gap(next_x, next_y) + 0.01 >= gap(dx, dy));
                assert!(!b.intersects(&d) || a.intersects(&c));
            }
        }
    }
}

#[test]
fn presets_zoom_as_one() {
    for doc in au_home::presets::builtin_presets().expect("built-in lobbies") {
        let home = fixture(doc);
        for (w, h) in [
            (1000., 640.),
            (1280., 752.),
            (1366., 700.),
            (1600., 900.),
            (1658., 1000.),
            (1920., 1000.),
            (2560., 1300.),
        ] {
            for (width, height) in [(w, h), (h, w)] {
                let bounds = Bounds {
                    origin: point(px(20.), px(30.)),
                    size: size(px(width), px(height)),
                };
                let base = StageArea::new(&home, bounds);
                for zoom in [0.5, 0.8, 1.1, 1.25, 1.5, 2.] {
                    check_zoom(&base, zoom);
                }
            }
        }
    }
}

#[gpui_kit::test]
fn tray_releases_tiles_and_restores_them_once(cx: &mut TestAppContext) {
    let engine = engine(fixture(pair()));
    let (_, view) = open(cx, engine.clone());
    let counts = || {
        engine
            .intents()
            .into_iter()
            .fold((0, 0), |(mounts, unmounts), intent| match intent {
                Intent::Widget(WidgetIntent::Mount { .. }) => (mounts + 1, unmounts),
                Intent::Widget(WidgetIntent::Unmount { .. }) => (mounts, unmounts + 1),
                _ => (mounts, unmounts),
            })
    };
    let (initial, _) = counts();
    assert!(initial >= 2);
    view.simulate_visibility_change(WindowVisibility::Hidden);
    paint(view);
    assert_eq!(counts(), (initial, initial));
    view.simulate_visibility_change(WindowVisibility::Visible);
    paint(view);
    assert_eq!(counts(), (initial * 2, initial));
}

#[gpui_kit::test]
fn one_pixel_resize_does_not_remount_widgets(cx: &mut TestAppContext) {
    let engine = engine(fixture(pair()));
    let (_, view) = open(cx, engine.clone());
    let mounts = || {
        engine
            .intents()
            .into_iter()
            .filter(|i| matches!(i, Intent::Widget(WidgetIntent::Mount { .. })))
            .count()
    };
    let before = mounts();
    assert!(before >= 2);
    view.simulate_resize(size(px(1279.), px(720.)));
    paint(view);
    assert_eq!(mounts(), before);
}

#[test]
fn window_zoom_keeps_widget_width_in_canvas_units() {
    let home = fixture(pair());
    let portrait = StageArea::new(
        &home,
        Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(360.), px(640.)),
        },
    );
    assert_eq!(portrait.content_unit(), 8.);
    assert_eq!(portrait.zoomed(1.25).content_unit(), 6.4);
    for (w, h) in [(1326., 800.), (1000., 640.)] {
        for zoom in [1., 1.25] {
            let bounds = Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(w / zoom), px(h / zoom)),
            };
            let area = StageArea::new(&home, bounds).zoomed(zoom);
            let width = area.tiles[0].bounds.size.width.as_f32() / area.content_unit();
            assert!((width - 24.).abs() < 0.001);
        }
    }
}

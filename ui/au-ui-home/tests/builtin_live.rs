//! Built-in live widgets, including the small landscape toolbar and the stage's shortcut tap.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

#[path = "support/tiles.rs"]
mod tiles;

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{EngineApi as _, HomeIntent, Intent};
use au_contracts::home::{Action, Variant};
use au_contracts::widget::{Block, WidgetFrame};
use au_testkit::FakeEngine;
use au_ui_home::blocks::{self, BlockCx, BlockTree};
use au_ui_kit::visualizer::Kind;
use au_ui_kit::{Registry, UiCx, home};
use gpui_kit::component::Root;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render, ScrollDelta, ScrollEvent,
    ScrollSource, Styled as _, TestAppContext, TouchPhase, VisualTestContext, Window, div, point, px, size,
};
use serde_json::json;
use tiles::{PHONE, UNIT};

#[test]
fn pictures_at_four_sizes() {
    for (id, variant) in [
        ("greeting", Variant::Bubble),
        ("news", Variant::Banner),
        ("ring", Variant::Bare),
        ("stats", Variant::Chip),
        ("bookmarks", Variant::Chip),
        ("clock", Variant::Bare),
        ("visualizer", Variant::Bare),
        ("picture", Variant::Banner),
        ("shortcut", Variant::Bare),
        ("hud-actions", Variant::Bare),
        ("hud-status", Variant::Bare),
    ] {
        tiles::picture("builtin_live", id, variant);
    }
}

#[test]
fn every_visualizer_is_available() {
    let widget = tiles::manifest("visualizer");
    let style = widget["settings"]
        .as_array()
        .expect("settings")
        .iter()
        .find(|field| field["key"] == "style")
        .expect("style setting");
    let options = style["options"].as_array().expect("styles");
    assert_eq!(options.len(), Kind::ALL.len());
    for kind in Kind::ALL {
        assert!(options.contains(&json!(kind.name())));
    }
}

struct Preview {
    id: &'static str,
    ui: UiCx,
    frame: WidgetFrame,
    tree: BlockTree,
    dimensions: [f32; 2],
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut blocks = BlockCx::new(&self.ui, &mut self.tree, "tile", self.id, UNIT, cx);
        let [w, h] = self.dimensions.map(|n| px(n * UNIT));
        div()
            .size_full()
            .child(blocks::draw(&self.frame, size(w, h), &mut blocks))
    }
}

fn paint(view: &mut VisualTestContext) {
    view.run_until_parked();
    view.update(|window, cx| window.simulate_next_frame(cx));
    view.update(|window, cx| window.draw(cx).clear(cx));
}

fn init(cx: &mut TestAppContext, engine: &FakeEngine) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        au_ui_kit::set_theme(&engine.slices().theme.borrow(), cx);
    });
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    id: &'static str,
    variant: Variant,
    dimensions: [f32; 2],
    viewport: [f32; 2],
) -> (Entity<Preview>, &'a mut VisualTestContext) {
    let engine = tiles::engine(id, variant, true);
    init(cx, &engine);
    let mut preview = None;
    let (_, view) = cx.add_window_view(|window, cx| {
        let ui = tiles::share(engine, cx);
        let body = cx.new(|_| Preview {
            id,
            ui,
            dimensions,
            frame: tiles::frame(id, dimensions),
            tree: BlockTree::default(),
        });
        preview = Some(body.clone());
        Root::new(body, window, cx)
    });
    view.simulate_resize(size(px(viewport[0]), px(viewport[1])));
    paint(view);
    (preview.expect("preview"), view)
}

#[gpui_kit::test]
fn news_rotates_every_8_s(cx: &mut TestAppContext) {
    let (preview, view) = open(cx, "news", Variant::Banner, PHONE, [360., 640.]);
    let at = point(px(80.), px(80.));
    let page = |view: &mut VisualTestContext| {
        view.update(|window, cx| {
            let current = preview.read(cx).tree.at(at).expect("current page").path[0];
            // The carousel paints one small dot per page along its bottom edge.
            let scale = window.scale_factor();
            let mut dots: Vec<_> = window
                .painted_quads()
                .into_iter()
                .filter_map(|q| {
                    let b = q.bounds;
                    let diameter = UNIT * 0.6 * scale;
                    if (b.size.width.0 - diameter).abs() > 1.
                        || (b.size.height.0 - diameter).abs() > 1.
                        || (b.origin.y.0 - (PHONE[1] - 1.) * UNIT * scale).abs() > 1.
                    {
                        return None;
                    }
                    Some((b.origin.x.0, q.background.as_solid()?))
                })
                .collect();
            dots.sort_by(|a, b| a.0.total_cmp(&b.0));
            // A dot can be painted by more than one layer; the place counts.
            dots.dedup_by(|a, b| (a.0 - b.0).abs() < 0.5);
            assert_eq!(dots.len(), 3);
            assert_eq!(dots[(current + 1) % 3].1, dots[(current + 2) % 3].1);
            assert_ne!(dots[current].1, dots[(current + 1) % 3].1);
            current
        })
    };
    view.simulate_mouse_move(at, None, Modifiers::none());
    paint(view);
    view.executor().advance_clock(Duration::from_secs(9));
    paint(view);
    assert_eq!(page(view), 0);
    view.simulate_mouse_move(point(px(300.), px(300.)), None, Modifiers::none());
    paint(view);
    for next in [1, 2, 0] {
        view.executor().advance_clock(Duration::from_secs(7));
        paint(view);
        assert_eq!(page(view), (next + 2) % 3);
        view.executor().advance_clock(Duration::from_millis(1050));
        paint(view);
        assert_eq!(page(view), next);
    }
}

#[gpui_kit::test]
fn landscape_hud_fits_three_targets_then_scrolls_to_more(cx: &mut TestAppContext) {
    let (preview, view) = open(cx, "hud-actions", Variant::Bare, PHONE, [640., 360.]);
    let check = |view: &mut VisualTestContext, targets: &[(f32, &str)]| {
        view.update(|_, cx| {
            let tree = &preview.read(cx).tree;
            for &(x, label) in targets {
                let hit = tree.at(point(px(x), px(40.))).expect("HUD button");
                assert!(matches!(hit.node.block, Block::Button { .. }));
                assert_eq!(hit.node.common.label.as_deref(), Some(label));
                assert!(hit.bounds.size.width >= px(44.) && hit.bounds.size.height >= px(44.));
            }
        });
    };
    check(
        view,
        &[(25., "Search"), (76., "Change the lobby"), (130., "Hide tiles")],
    );
    view.simulate_event(ScrollEvent {
        position: point(px(80.), px(40.)),
        source: ScrollSource::Pointer,
        touch_phase: TouchPhase::Started,
        delta: ScrollDelta::Pixels(point(px(0.), px(-90.))),
        ..ScrollEvent::default()
    });
    paint(view);
    check(view, &[(40., "All lobbies"), (125., "Settings")]);
}

#[gpui_kit::test]
fn shortcut_runs_any_action(cx: &mut TestAppContext) {
    let engine = tiles::engine("shortcut", Variant::Bare, false);
    let sleep = json!({"name":"sound.sleep","args":{"minutes":30}});
    let stats = json!({"name":"app.open","args":{"page":"stats"}});
    let mut lobby = engine.slices().home.borrow().as_ref().clone();
    lobby.doc = Arc::new(
        serde_json::from_value(json!({
            "id":"sample","layouts":{"landscape":{"tiles":[
                {"id":"nap","widget":"shortcut","rect":[8,8,10,10],"actions":{"tap":sleep}},
                {"id":"week","widget":"shortcut","rect":[24,8,10,10],"actions":{"tap":stats}}
            ]}}
        }))
        .expect("shortcut lobby"),
    );
    engine.set_home(lobby);
    for instance in ["nap", "week"] {
        engine.set_frame(instance, tiles::frame("shortcut", [10., 10.]));
    }
    init(cx, &engine);
    let (_, view) = cx.add_window_view(|window, cx| {
        let ui = tiles::share(engine.clone(), cx);
        let mut registry = Registry::default();
        au_ui_home::register(&mut registry);
        registry.install(cx);
        Root::new(Registry::open(home(), &ui, window, cx), window, cx)
    });
    view.simulate_resize(size(px(1280.), px(720.)));
    paint(view);
    for x in [104., 232.] {
        view.simulate_click(point(px(x), px(104.)), Modifiers::none());
        paint(view);
    }
    let actual: Vec<_> = engine
        .intents()
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::Home(HomeIntent::Act { action }) => Some(action),
            _ => None,
        })
        .collect();
    let expected: Vec<Action> = serde_json::from_value(json!([sleep, stats])).expect("user actions");
    assert_eq!(actual, expected);
}

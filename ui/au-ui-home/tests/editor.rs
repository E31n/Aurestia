//! Direct manipulation through the Home route. Only the fake's write side is supplied here.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{EngineApi as _, HomeIntent, Intent, Query, QueryResult, WidgetIntent, WidgetsSlice};
use au_contracts::home::{ArtPreview, ArtProblem, ArtRef, EditOp, HomeDoc, LayoutKind, Rect, Scene, TileMove};
use au_contracts::nav::RouteKind;
use au_contracts::theme::ThemeMode;
use au_contracts::widget::WidgetInfo;
use au_home::edit::apply;
use au_testkit::FakeEngine;
use au_ui_home::editor::{fit, make_room, snap_with_spacing};
use au_ui_kit::controls::{field, field_state};
use au_ui_kit::{Registry, UiCx, set_theme, t, testing::shot};
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, ClipboardItem, Context, Entity, Focusable as _, IntoElement, KeyDownEvent, Keystroke,
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, PlatformInput, Point, Render,
    Subscription, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, Window, point, px, size,
};
use serde_json::json;
use support::{engine, fixture, page, words};

fn lobby() -> HomeDoc {
    serde_json::from_value(json!({"id":"local", "layouts":{"landscape":{"tiles":[
        {"id":"one","widget":"library","rect":[10,10,20,12],"actions":{"tap":{"name":"open"}}},
        {"id":"two","widget":"clock","rect":[40,10,20,12]}
    ]}, "portrait":{"tiles":[{"id":"small","widget":"clock","rect":[12,20,8,10]}]}}}))
    .unwrap_or_else(|e| panic!("{e}"))
}

fn sample(doc: HomeDoc, copy: bool) -> Arc<FakeEngine> {
    let mut home = fixture(doc);
    home.copy_on_edit = copy;
    let fake = engine(home);
    let installed = "Library Clock Radio Playlists News Sources Bookmarks Mixes Stats Picture"
        .split_whitespace()
        .map(|name| {
            let id = name.to_lowercase();
            fake.set_frame(&format!("hand:{id}"), words(&format!("{name} live")));
            serde_json::from_value::<WidgetInfo>(json!({
                "name":name, "id":id, "version":"1", "author":"", "kind":"blocks", "origin":"builtin",
                "grants":[], "min":[12,9], "default":[20,12], "max":[32,24], "settings":[], "state":{"kind":"ready"}
            }))
            .unwrap_or_else(|e| panic!("{e}"))
        })
        .collect();
    fake.set_widgets(WidgetsSlice {
        installed,
        ..Default::default()
    });
    fake
}

fn paint(view: &mut VisualTestContext) {
    view.run_until_parked();
    view.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn open(cx: &mut TestAppContext, fake: Arc<FakeEngine>) -> (UiCx, &mut VisualTestContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&fake.slices().theme.borrow(), cx);
    });
    let mut shared = None;
    let (_, view) = cx.add_window_view(|window, cx| {
        let (ui, lobby) = page(au_ui_kit::home(), fake, window, cx);
        shared = Some(ui);
        Root::new(lobby, window, cx)
    });
    view.simulate_resize(size(px(1280.), px(720.)));
    view.simulate_accessibility_activation();
    paint(view);
    (shared.unwrap_or_else(|| panic!("opened")), view)
}

fn labels(view: &mut VisualTestContext) -> String {
    paint(view);
    let tree = view.update(|window, _| window.debug_a11y_tree_json());
    tree.into_iter().next().unwrap_or_else(|| panic!("tree"))
}

fn p(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

fn key(v: &mut VisualTestContext, keys: &str) {
    for k in keys.split(' ') {
        v.simulate_keystrokes(k);
        paint(v);
    }
}

fn bounds(v: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    paint(v);
    v.debug_bounds(name).unwrap_or_else(|| panic!("{name}"))
}

fn click(v: &mut VisualTestContext, at: Point<Pixels>) {
    v.simulate_click(at, Modifiers::none());
    paint(v);
}

fn pull(v: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    v.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    v.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    paint(v);
}

fn drop_at(v: &mut VisualTestContext, to: Point<Pixels>) {
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    paint(v);
}

fn edits(fake: &FakeEngine) -> Vec<EditOp> {
    fake.intents()
        .into_iter()
        .filter_map(|i| match i {
            Intent::Home(HomeIntent::Edit { op }) => Some(op),
            _ => None,
        })
        .collect()
}

fn replay(v: &mut VisualTestContext, fake: &FakeEngine, start: usize) -> Arc<HomeDoc> {
    let mut home = (**fake.slices().home.borrow()).clone();
    for op in &edits(fake)[start..] {
        home.doc = Arc::new(apply(&home.doc, op).unwrap_or_else(|e| panic!("{e}")));
    }
    let doc = home.doc.clone();
    fake.set_home(home);
    paint(v);
    doc
}

struct PaletteDialog {
    input: Entity<InputState>,
    _keys: Subscription,
}

impl Render for PaletteDialog {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        field(&self.input, "Search").id("palette-dialog-input")
    }
}

fn open_search_dialog(v: &mut VisualTestContext) -> (Entity<InputState>, Rc<RefCell<Vec<String>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorded = seen.clone();
    let input = v.update(|window, cx| {
        let input = field_state("Search", window, cx);
        let focus = input.focus_handle(cx);
        let handle = window.window_handle();
        let dialog_input = input.clone();
        let dialog_focus = focus.clone();
        let view = cx.new(|cx: &mut Context<PaletteDialog>| {
            let keys = cx.intercept_keystrokes(move |event, window, cx| {
                if window.window_handle() != handle || !dialog_focus.is_focused(window) {
                    return;
                }
                let key = event.keystroke.key.as_str();
                if !event.keystroke.modifiers.modified() && matches!(key, "up" | "down" | "enter" | "escape") {
                    recorded.borrow_mut().push(key.to_owned());
                    if key == "escape" {
                        window.close_dialog(cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
            PaletteDialog {
                input: dialog_input,
                _keys: keys,
            }
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.entrance(DialogEntrance::None).child(view.clone())
        });
        focus.focus(window, cx);
        input
    });
    paint(v);
    (input, seen)
}

#[gpui_kit::test]
fn dialog_owns_lobby_keystrokes(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (ui, v) = open(cx, fake.clone());
    v.update(|window, _| window.activate_window());

    // Normal lobby: dialog owns text, editing, navigation and Escape.
    let (input, seen) = open_search_dialog(v);
    key(v, "e a f backspace left h");
    assert_eq!(v.update(|_, cx| input.read(cx).value().to_string()), "eha");
    key(v, "right backspace");
    assert_eq!(v.update(|_, cx| input.read(cx).value().to_string()), "eh");
    key(v, "ctrl-, up down enter ctrl-z");
    assert!(v.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(v.update(|_, cx| ui.nav.current(cx).kind), RouteKind::Home);
    assert!(v.debug_bounds("editor-one").is_none());
    assert!(v.debug_bounds("editor-sheet").is_none());
    assert!(edits(&fake).is_empty());
    assert!(!fake.intents().contains(&Intent::Home(HomeIntent::Undo)));
    key(v, "escape");
    assert!(!v.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(*seen.borrow(), ["up", "down", "enter", "escape"]);

    // Once dismissed, normal lobby shortcuts work again.
    key(v, "e tab");
    assert!(v.debug_bounds("editor-one").is_some());
    assert!(v.debug_bounds("tile-bar").is_some());

    // Edit mode with a selected tile: dialog still owns text, editing, navigation and Escape.
    let (input, seen) = open_search_dialog(v);
    key(v, "e a f h left right up down backspace delete");
    assert_eq!(v.update(|_, cx| input.read(cx).value().to_string()), "eaf");
    key(v, "ctrl-d ctrl-z enter");
    assert!(v.update(|window, cx| window.has_active_dialog(cx)));
    assert!(v.debug_bounds("editor-one").is_some());
    assert!(v.debug_bounds("tile-bar").is_some());
    assert!(v.debug_bounds("editor-sheet").is_none());
    assert!(v.debug_bounds("tile-settings").is_none());
    assert!(edits(&fake).is_empty());
    assert!(!fake.intents().contains(&Intent::Home(HomeIntent::Undo)));
    key(v, "escape");
    assert!(!v.update(|window, cx| window.has_active_dialog(cx)));
    assert!(v.debug_bounds("editor-one").is_some());
    assert_eq!(*seen.borrow(), ["up", "down", "enter", "escape"]);
    key(v, "escape escape");
    assert!(v.debug_bounds("editor-one").is_none());

    // Hidden tiles stay hidden while a dialog is open and restore after dismissal.
    v.update(|_, cx| Registry::run("home.hideTiles", None, &ui, cx).expect("hide"));
    paint(v);
    assert!(v.debug_bounds("lobby-tile-one").is_none());
    let (input, _) = open_search_dialog(v);
    key(v, "e");
    assert_eq!(v.update(|_, cx| input.read(cx).value().to_string()), "e");
    assert!(v.debug_bounds("lobby-tile-one").is_none());
    key(v, "escape");
    assert!(v.debug_bounds("lobby-tile-one").is_none());
    key(v, "e");
    assert!(v.debug_bounds("lobby-tile-one").is_some());
}

#[gpui_kit::test]
fn loose_and_fixed(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (ui, v) = open(cx, fake.clone());
    click(v, p(140., 120.));
    let fixed = ["lobby-tile-one", "lobby-tile-two"].map(|id| bounds(v, id));
    click(v, p(24., 24.));
    assert_eq!(fixed, ["editor-one", "editor-two"].map(|id| bounds(v, id)));
    assert!(v.debug_bounds("editor-one").is_some());
    click(v, p(140., 120.));
    key(v, "escape");
    assert!(v.debug_bounds("tile-bar").is_none() && v.debug_bounds("editor-bar").is_some());
    key(v, "escape");
    assert!(v.debug_bounds("editor-one").is_none());
    key(v, "e");
    click(v, p(800., 260.));
    assert!(v.debug_bounds("editor-one").is_none());
    v.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: p(800., 260.),
        click_count: 2,
        modifiers: Modifiers::none(),
        first_mouse: false,
    });
    drop_at(v, p(800., 260.));
    assert!(v.debug_bounds("editor-one").is_some());
    assert!(v.debug_bounds("editor-sheet").is_some());
    key(v, "escape e");
    assert!(v.debug_bounds("editor-one").is_none());
    assert_eq!(
        fake.intents()
            .iter()
            .filter(|i| matches!(i, Intent::Home(HomeIntent::Act { .. })))
            .count(),
        1
    );
    v.update(|_, cx| Registry::run("home.loosen", None, &ui, cx).expect("command"));
    assert!(bounds(v, "editor-one").size.width > px(0.));
}

#[gpui_kit::test]
fn grabbed_point_stays_under_the_pointer(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (_, v) = open(cx, fake.clone());
    key(v, "e");
    for (w, h) in [(1280., 720.), (1650., 720.), (900., 830.)] {
        v.simulate_resize(size(px(w), px(h)));
        let start = bounds(v, "editor-one");
        let grab = start.origin + p(22., 18.);
        let to = grab + p(225., 163.);
        pull(v, grab, to);
        let r = bounds(v, "editor-one");
        let error = r.origin + p(22. * 1.02, 18. * 1.02) - to;
        assert!(error.x.abs() <= px(1.) && error.y.abs() <= px(1.), "{error:?}");
        drop_at(v, to);
    }
    assert_eq!(edits(&fake).len(), 3);
}

#[gpui_kit::test]
fn neighbours_make_room(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (_, v) = open(cx, fake.clone());
    key(v, "e");
    let before = bounds(v, "editor-two");
    pull(v, p(160., 128.), p(400., 128.));
    assert_ne!(bounds(v, "editor-two"), before);
    assert!(v.debug_bounds("editor-guide").is_some());
    v.simulate_mouse_move(
        p(400., 350.),
        MouseButton::Left,
        Modifiers {
            alt: true,
            ..Modifiers::none()
        },
    );
    assert_eq!(bounds(v, "editor-two"), before);
    assert!(v.debug_bounds("editor-guide").is_none());
    assert!(edits(&fake).is_empty());
    drop_at(v, p(400., 128.));
    assert!(matches!(edits(&fake).as_slice(), [EditOp::MoveTiles { tiles, .. }] if tiles.len() == 2));
    let doc = replay(v, &fake, 0);
    assert_eq!(doc.layouts.landscape.tiles[0].rect.x, 40.);
    assert_ne!(doc.layouts.landscape.tiles[1].rect, doc.layouts.landscape.tiles[0].rect);
}

#[gpui_kit::test]
fn resize_from_edges_and_corners(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (_, v) = open(cx, fake.clone());
    key(v, "e");
    pull(v, p(245., 130.), p(140., 130.));
    assert!(v.debug_bounds("editor-size").is_some());
    drop_at(v, p(140., 130.));
    let doc = replay(v, &fake, 0);
    assert_eq!(doc.layouts.landscape.tiles[0].rect.w, 12.);
    pull(v, p(174., 173.), p(510., 400.));
    drop_at(v, p(510., 400.));
    let r = replay(v, &fake, 1).layouts.landscape.tiles[0].rect;
    assert_eq!((r.x, r.y, r.w, r.h), (10., 10., 32., 24.));
}

#[gpui_kit::test]
fn several_at_once(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (_, v) = open(cx, fake.clone());
    key(v, "e");
    pull(v, p(60., 60.), p(510., 200.));
    drop_at(v, p(510., 200.));
    pull(v, p(160., 120.), p(176., 200.));
    drop_at(v, p(176., 200.));
    let doc = replay(v, &fake, 0);
    assert_eq!(
        doc.layouts.landscape.tiles.iter().map(|t| t.rect.y).collect::<Vec<_>>(),
        [20., 20.]
    );
    let shift = Modifiers {
        shift: true,
        ..Modifiers::none()
    };
    v.simulate_click(p(420., 200.), shift);
    key(v, "right");
    assert!(matches!(&edits(&fake)[1], EditOp::MoveTiles { tiles, .. } if tiles.len()==1));
    v.simulate_click(p(420., 200.), shift);
    key(v, "delete");
    assert!(replay(v, &fake, 1).layouts.landscape.tiles.is_empty());
}

#[gpui_kit::test]
fn drag_from_sheet_and_remove(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (_, v) = open(cx, fake.clone());
    key(v, "e a");
    let mounted = || {
        fake.intents()
            .into_iter()
            .filter_map(|i| match i {
                Intent::Widget(WidgetIntent::Mount { instance, .. }) if instance.starts_with("hand:") => Some(instance),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(mounted().is_empty());
    assert!(!labels(v).contains("Library live"));
    fake.set_frame("hand:library", words("New songs"));
    assert!(!labels(v).contains("New songs"));
    key(v, "p i c");
    let card = bounds(v, "card-picture");
    assert!(v.debug_bounds("card-library").is_none());
    pull(v, card.center(), p(720., 400.));
    assert!(v.debug_bounds("editor-sheet").is_none());
    assert_eq!(mounted(), ["hand:picture"]);
    assert!(edits(&fake).is_empty());
    drop_at(v, p(720., 400.));
    let doc = replay(v, &fake, 0);
    let tile = &doc.layouts.landscape.tiles[2];
    assert_eq!(tile.widget, "picture");
    let r = tile.rect;
    assert_eq!((r.x, r.y, r.w, r.h), (80., 44., 20., 12.));
    let bin = bounds(v, "editor-bar").center();
    pull(v, p(720., 400.), bin);
    assert!(v.debug_bounds("tile-bar").is_none());
    drop_at(v, bin);
    assert_eq!(replay(v, &fake, 1).layouts.landscape.tiles.len(), 2);
}

#[gpui_kit::test]
fn undo_chip(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (_, v) = open(cx, fake.clone());
    key(v, "e tab right");
    let chip = bounds(v, "editor-undo");
    v.executor().advance_clock(Duration::from_millis(3900));
    assert_eq!(bounds(v, "editor-undo"), chip);
    v.simulate_mouse_move(chip.center(), None, Modifiers::none());
    v.executor().advance_clock(Duration::from_secs(2));
    assert_eq!(bounds(v, "editor-undo"), chip);
    click(v, chip.center());
    assert!(fake.intents().contains(&Intent::Home(HomeIntent::Undo)));
    key(v, "tab down");
    v.simulate_mouse_move(p(600., 300.), None, Modifiers::none());
    v.executor().advance_clock(Duration::from_millis(4100));
    paint(v);
    assert!(v.debug_bounds("editor-undo").is_none());
}

#[gpui_kit::test]
fn keyboard_only(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let _keys = cx.update(|cx| {
        cx.intercept_keystrokes(|event, _, _| {
            if matches!(event.keystroke.key.as_str(), "right" | "down") {
                assert!(au_ui_kit::player_keys::control_owns_key(event));
            }
        })
    });
    let (_, v) = open(cx, fake.clone());
    key(v, "e tab");
    assert!(labels(v).contains("Library"));
    for (i, k) in ["right", "shift-down", "ctrl-d", "delete", "a", "right", "enter"]
        .into_iter()
        .enumerate()
    {
        let n = edits(&fake).len();
        key(v, k);
        let doc = replay(v, &fake, n);
        let tiles = &doc.layouts.landscape.tiles;
        match i {
            0 => assert_eq!(tiles[0].rect.x, 11.),
            1 => assert_eq!(tiles[0].rect.h, 13.),
            2 => assert_eq!(tiles[2].widget, "library"),
            3 => assert_eq!(tiles.len(), 2),
            6 => assert_eq!(tiles[2].widget, "clock"),
            _ => {}
        }
    }
    key(v, "ctrl-z ctrl-shift-z escape escape");
    assert!(fake.intents().contains(&Intent::Home(HomeIntent::Redo)));
    assert!(v.debug_bounds("editor-one").is_none());
}

#[gpui_kit::test]
fn never_locked_out(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (ui, v) = open(cx, fake.clone());
    key(v, "e tab delete");
    replay(v, &fake, 0);
    key(v, "tab delete");
    assert!(replay(v, &fake, 1).layouts.landscape.tiles.is_empty());
    for method in 0..3 {
        match method {
            0 => key(v, "ctrl-,"),
            1 => v.update(|_, cx| Registry::run("home.settings", None, &ui, cx).expect("palette")),
            _ => {
                v.simulate_mouse_down(p(500., 300.), MouseButton::Left, Modifiers::none());
                v.executor().advance_clock(Duration::from_millis(650));
                v.run_until_parked();
                drop_at(v, p(500., 300.));
            }
        }
        v.update(|_, cx| {
            assert_eq!(ui.nav.current(cx).kind, RouteKind::Settings);
            ui.nav.back(cx);
        });
        paint(v);
    }
}

#[gpui_kit::test]
fn too_small_for_a_finger(cx: &mut TestAppContext) {
    let (_, v) = open(cx, sample(lobby(), false));
    v.simulate_resize(size(px(360.), px(640.)));
    key(v, "e");
    let reason = t!("editor.small");
    assert!(labels(v).contains(&*reason));
    assert!((bounds(v, "editor-small").size.width - px(32.)).abs() < px(1.));
}

#[gpui_kit::test]
fn grid_and_click_to_add(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (_, v) = open(cx, fake.clone());
    key(v, "e tab right");
    let tile = bounds(v, "editor-one");
    assert!(!tile.intersects(&bounds(v, "editor-undo")));
    press(v, "editor-add");
    for (w, h) in [(1000., 640.), (1600., 900.)] {
        v.simulate_resize(size(px(w), px(h)));
        let panel = bounds(v, "editor-sheet");
        let cards: Vec<_> =
            "card-library card-clock card-radio card-playlists card-news card-sources card-bookmarks card-mixes"
                .split_whitespace()
                .map(|id| bounds(v, id))
                .collect();
        for (i, b) in cards.iter().enumerate() {
            assert_eq!(b.intersect(&panel), *b);
            assert!(b.size.width >= px(220.) && b.size.height >= px(120.));
            assert!(!tile.intersects(b) && !cards[..i].iter().any(|r| r.intersects(b)));
        }
        let icon = bounds(v, "card-icon-library");
        let label = bounds(v, "card-label-library");
        assert_eq!(cards[0].intersect(&icon), icon);
        assert_eq!(cards[0].intersect(&label), label);
        assert!(icon.bottom() < label.origin.y && label.size.height >= px(18.));
        let last = cards.iter().map(|b| b.bottom()).fold(px(0.), Pixels::max);
        assert!(
            (panel.bottom() - last - px(12.)).abs() < px(1.),
            "the rows fill the sheet"
        );
        assert!(v.debug_bounds("card-picture").is_none());
    }
    press(v, "card-news");
    assert!(v.debug_bounds("editor-sheet").is_none());
    assert_eq!(replay(v, &fake, 0).layouts.landscape.tiles[2].widget, "news");
    assert!(v.debug_bounds("tile-bar").is_some());
}

fn press(v: &mut VisualTestContext, id: &'static str) {
    let button = bounds(v, id);
    click(v, button.center());
}

fn copy_picture(v: &mut VisualTestContext, fake: &FakeEngine, link: &str, has_alpha: bool) {
    fake.answer(
        Query::ArtPreview { link: link.into() },
        QueryResult::ArtPreview(Ok(ArtPreview {
            link: link.into(),
            image_url: link.into(),
            page: None,
            path: String::new(),
            width: 40,
            height: 60,
            bytes: 900,
            has_alpha,
        })),
    );
    v.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(link.into())));
}

#[gpui_kit::test]
fn background_only_changes_the_scene_picture(cx: &mut TestAppContext) {
    let mut doc = lobby();
    let mut hero = support::document().hero.expect("reference character");
    hero.flip = true;
    hero.reactions = ["playing", "paused", "tap", "hold"]
        .into_iter()
        .map(|when| {
            serde_json::from_value(json!({"when":when,"clip":{"kind":"file","path":"portrait.skel"}}))
                .expect("skin reaction")
        })
        .collect();
    doc.hero = Some(hero);
    doc.scene.dim = 0.12;
    doc.scene.focal.x = 0.3;
    // Meant for the cover that the theme shows, not for a picture that somebody chose.
    doc.scene.blur = 40.;
    let fake = sample(doc.clone(), false);
    let (_, v) = open(cx, fake.clone());
    key(v, "e");
    let link = "https://pictures.example/transparent.png";
    copy_picture(v, &fake, link, true);
    press(v, "editor-character-menu");
    assert!(v.debug_bounds("editor-mirror").is_some());
    press(v, "editor-background");
    assert!(v.debug_bounds("background-file").is_some());
    assert!(v.debug_bounds("editor-replace").is_none());
    assert!(v.debug_bounds("editor-mirror").is_none());
    assert!(v.debug_bounds("background-paste").is_some());
    press(v, "background-link");
    assert!(labels(v).contains(&*t!("editor.background-link")));
    press(v, "art-link-paste");
    assert!(edits(&fake).is_empty());
    assert!(!fake.asked().iter().any(|q| matches!(q, Query::ArtPreview { .. })));
    press(v, "art-link-apply");
    assert!(!v.update(|window, cx| window.has_active_dialog(cx)));
    assert!(matches!(edits(&fake).as_slice(), [EditOp::SetScene { .. }]));
    assert!(v.debug_bounds("editor-offer").is_none());
    let changed = replay(v, &fake, 0);
    doc.scene.art = ArtRef::Link {
        url: link.into(),
        fallback: "dawn-relay".into(),
    };
    doc.scene.blur = 0.;
    assert_eq!(*changed, doc);

    press(v, "editor-background");
    press(v, "background-reset");
    doc.scene.art = Scene::default().art;
    assert_eq!(*replay(v, &fake, 1), doc);
    press(v, "editor-undo");
    assert!(fake.intents().contains(&Intent::Home(HomeIntent::Undo)));
}

#[gpui_kit::test]
fn compact_character_menu_keeps_an_opaque_picture_off_the_background(cx: &mut TestAppContext) {
    let mut doc = lobby();
    doc.scene.art = ArtRef::Cover;
    let fake = sample(doc.clone(), false);
    let (_, v) = open(cx, fake.clone());
    v.simulate_resize(size(px(320.), px(640.)));
    key(v, "e");
    let character = bounds(v, "editor-character-menu");
    assert!(character.right() <= bounds(v, "editor-background").origin.x);
    let link = "https://pictures.example/opaque.jpg";
    copy_picture(v, &fake, link, false);
    press(v, "editor-character-menu");
    assert!(v.debug_bounds("editor-replace").is_some());
    assert!(v.debug_bounds("background-reset").is_none());
    assert!(v.debug_bounds("character-remove").is_none());
    assert!(v.debug_bounds("character-paste").is_some());
    press(v, "character-link");
    assert!(labels(v).contains(&*t!("editor.character-link")));
    key(v, "ctrl-v");
    assert!(edits(&fake).is_empty());
    key(v, "enter");
    assert!(matches!(edits(&fake).as_slice(), [EditOp::SetHero { hero: Some(_) }]));
    assert!(v.debug_bounds("editor-offer").is_none());
    let changed = replay(v, &fake, 0);
    let hero = changed.hero.as_ref().expect("new character");
    assert!(matches!(&hero.art, ArtRef::Link { url, .. } if url == link));
    assert_eq!(changed.scene, doc.scene);
    press(v, "editor-character-menu");
    press(v, "character-remove");
    assert_eq!(*replay(v, &fake, 1), doc);
}

#[gpui_kit::test]
fn art_link_errors_stay_editable_and_cancel_restores_shortcuts(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (_, v) = open(cx, fake.clone());
    v.update(|window, _| window.activate_window());
    key(v, "e");
    press(v, "editor-background");
    press(v, "background-link");
    key(v, "e a f h backspace enter");
    assert!(labels(v).contains(&*t!("editor.link-invalid")));
    assert!(v.debug_bounds("editor-sheet").is_none());
    assert!(v.debug_bounds("editor-one").is_some());
    assert!(!fake.asked().iter().any(|q| matches!(q, Query::ArtPreview { .. })));

    let link = "https://pictures.example/blocked";
    let query = Query::ArtPreview { link: link.into() };
    fake.answer(query.clone(), QueryResult::ArtPreview(Err(ArtProblem::Blocked)));
    v.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(link.into())));
    key(v, "ctrl-a ctrl-v enter");
    assert!(fake.asked().contains(&query));
    assert!(labels(v).contains(&*t!("editor.art-blocked")));
    key(v, "backspace");
    assert!(!labels(v).contains(&*t!("editor.art-blocked")));
    key(v, "escape");
    assert!(!v.update(|window, cx| window.has_active_dialog(cx)));
    key(v, "a");
    assert!(v.debug_bounds("editor-sheet").is_some());
    key(v, "escape");

    press(v, "editor-character-menu");
    press(v, "character-link");
    press(v, "art-link-paste");
    press(v, "art-link-cancel");
    assert!(!v.update(|window, cx| window.has_active_dialog(cx)));
    assert!(edits(&fake).is_empty());
}

#[gpui_kit::test]
fn direct_clipboard_action_keeps_the_selected_layer(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (_, v) = open(cx, fake.clone());
    key(v, "e");
    copy_picture(v, &fake, "https://pictures.example/opaque.jpg", false);
    press(v, "editor-character-menu");
    press(v, "character-paste");
    assert!(matches!(edits(&fake).as_slice(), [EditOp::SetHero { hero: Some(_) }]));
    copy_picture(v, &fake, "https://pictures.example/transparent.png", true);
    press(v, "editor-background");
    key(v, "ctrl-v");
    assert!(matches!(edits(&fake).last(), Some(EditOp::SetScene { .. })));
    assert!(!v.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn corners_and_context_menu(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (_, v) = open(cx, fake.clone());
    let mut home = (**fake.slices().home.borrow()).clone();
    for (x, y) in [(0., 0.), (140., 0.), (140., 78.), (0., 78.)] {
        let r = &mut Arc::make_mut(&mut home.doc).layouts.landscape.tiles[0].rect;
        (r.x, r.y) = (x, y);
        fake.set_home(home.clone());
        let tile = bounds(v, "lobby-tile-one");
        v.simulate_mouse_down(tile.center(), MouseButton::Right, Modifiers::none());
        v.simulate_mouse_up(tile.center(), MouseButton::Right, Modifiers::none());
        press(v, "menu-edit");
        let bar = bounds(v, "tile-bar");
        assert!(
            bar.origin.x >= px(0.) && bar.origin.y >= px(0.) && bar.right() <= px(1280.) && bar.bottom() <= px(720.)
        );
        assert!(!bar.intersects(&tile));
        press(v, "editor-done");
    }
    assert!(edits(&fake).is_empty());
}

#[gpui_kit::test]
fn history_controls(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (_, v) = open(cx, fake.clone());
    key(v, "e");
    let mut home = (**fake.slices().home.borrow()).clone();
    for (button, intent) in [("bar-undo", HomeIntent::Undo), ("bar-redo", HomeIntent::Redo)] {
        press(v, button);
        assert!(!fake.intents().contains(&Intent::Home(intent.clone())));
        home.can_undo = button == "bar-undo";
        home.can_redo = !home.can_undo;
        fake.set_home(home.clone());
        press(v, button);
        assert!(fake.intents().contains(&Intent::Home(intent)));
    }
}

#[test]
fn usual_spacing() {
    let layout = lobby().layouts.landscape;
    let r = Rect {
        x: 18.,
        ..layout.tiles[0].rect
    };
    let snap = |r, free| snap_with_spacing(&layout, &["one"], r, free);
    let (placed, _, bars) = snap(r, false);
    assert!((placed.x - 18.4).abs() < 0.001 && bars.len() == 1);
    assert_eq!((bars[0].w, bars[0].h), (1.6, 12.));
    assert_eq!(snap(r, true), (r, vec![], vec![]));
    assert!(snap(Rect { y: 30., ..r }, false).2.is_empty());
    assert!(snap(Rect { x: 17., ..r }, false).2.is_empty());
}

#[gpui_kit::test]
fn first_change_makes_a_copy(cx: &mut TestAppContext) {
    let mut doc = lobby();
    doc.layouts.portrait.tiles.clear();
    let fake = sample(doc, true);
    let (_, v) = open(cx, fake.clone());
    key(v, "e tab right");
    let copy = t!("editor.copy");
    assert!(labels(v).contains(&*copy));
    let doc = replay(v, &fake, 0);
    assert_eq!(doc.layouts.portrait.tiles.len(), 2);
    key(v, "left");
    assert!(!labels(v).contains(&*copy));
}

#[gpui_kit::test]
fn touch_drag(cx: &mut TestAppContext) {
    let fake = sample(lobby(), false);
    let (_, v) = open(cx, fake.clone());
    key(v, "e");
    for (phase, position) in [
        (TouchPhase::Started, p(160., 128.)),
        (TouchPhase::Moved, p(240., 208.)),
        (TouchPhase::Ended, p(240., 208.)),
    ] {
        v.simulate_event(TouchEvent {
            id: TouchId(1),
            phase,
            position,
            predicted_position: None,
            force: None,
        });
    }
    assert_eq!(replay(v, &fake, 0).layouts.landscape.tiles[0].rect.x, 20.);
}

#[test]
fn intentional_overlaps_stay_put() {
    let mut layout = lobby().layouts.landscape;
    let mut step = TileMove {
        id: "one".into(),
        rect: layout.tiles[1].rect,
    };
    step.rect.x += 14.;
    assert!(make_room(&layout, LayoutKind::Landscape, std::slice::from_ref(&step)).is_empty());
    step.rect.x -= 14.;
    let moved = make_room(&layout, LayoutKind::Landscape, std::slice::from_ref(&step));
    assert_eq!(moved.len(), 1);
    assert_eq!((moved[0].rect.y - 10.).abs(), 12.);
    layout.tiles[0].rect.x = 23.;
    assert!(make_room(&layout, LayoutKind::Landscape, &[step]).is_empty());
}

#[test]
fn fit_keeps_order_and_fits_canvas() {
    let source = support::document().layouts.landscape;
    let other = fit(&source, LayoutKind::Portrait);
    assert_eq!(source.tiles.len(), other.tiles.len());
    for (a, b) in source.tiles.iter().zip(&other.tiles) {
        assert_eq!((&a.id, &a.widget, &a.config), (&b.id, &b.widget, &b.config));
        let r = b.rect;
        assert!(r.x >= 0. && r.y >= 0. && r.x + r.w <= 90.001 && r.y + r.h <= 160.001 && r.w >= 6. && r.h >= 5.);
    }
}

#[test]
fn pictures() {
    std::fs::create_dir_all(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/shots/editor"))
        .expect("folder");
    for name in ["fixed", "loose", "dragging", "sheet", "phone"] {
        let (w, h) = if name == "phone" { (360., 640.) } else { (1280., 720.) };
        let dimensions = size(px(w), px(h));
        shot(&format!("editor/{name}"), dimensions, ThemeMode::Dark, |window, cx| {
            // This fixture opens the editor directly, bypassing the shell's
            // single-colour default. The kit gallery covers gradients.
            au_ui_kit::set_gradient(false, cx);
            let doc = if name == "dragging" {
                lobby()
            } else {
                support::document()
            };
            let view = page(au_ui_kit::home(), sample(doc, false), window, cx).1;
            window.defer(cx, move |window, cx| {
                window.draw(cx).clear(cx);
                if name != "fixed" {
                    for key in if name == "sheet" { &["e", "a"][..] } else { &["e"][..] } {
                        window.dispatch_event(
                            PlatformInput::KeyDown(KeyDownEvent {
                                keystroke: Keystroke::parse(key).expect("shortcut"),
                                is_held: false,
                                prefer_character_input: false,
                            }),
                            cx,
                        );
                    }
                }
                if name == "dragging" {
                    window.draw(cx).clear(cx);
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position: p(160., 128.),
                            click_count: 1,
                            modifiers: Modifiers::none(),
                            first_mouse: false,
                        }),
                        cx,
                    );
                    window.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position: p(380., 128.),
                            pressed_button: Some(MouseButton::Left),
                            modifiers: Modifiers::none(),
                        }),
                        cx,
                    );
                }
                window.refresh();
            });
            view
        });
    }
}

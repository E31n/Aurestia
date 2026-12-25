//! Exercise settings through the same input route as the lobby.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod support;

use std::sync::Arc;

use au_contracts::engine::{EngineApi as _, HomeIntent, Intent, WidgetsSlice};
use au_contracts::home::{EditOp, HomeDoc, LayoutKind, Paint, Tile};
use au_contracts::widget::WidgetInfo;
use au_home::edit::apply;
use au_testkit::FakeEngine;
use au_ui_kit::{IconName, set_theme};
use gpui_kit::component::Root;
use gpui_kit::{Bounds, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext, point, px, size};
use serde_json::json;
use support::{engine, fixture, page};

fn sample(locked: bool) -> Arc<FakeEngine> {
    let mut doc: HomeDoc = serde_json::from_value(json!({
        "id":"local", "layouts":{
            "landscape":{"tiles":[
                {"id":"one","widget":"library","rect":[10,10,20,12],"locked":locked,"config":{"keep":1}},
                {"id":"two","widget":"clock","rect":[108,45,20,12]}
            ]},
            "portrait":{"tiles":[{"id":"small","widget":"library","rect":[62,130,20,12]}]}
        }
    }))
    .expect("lobby");
    doc.skin = support::document().skin;
    let fake = engine(fixture(doc));
    let library: WidgetInfo = serde_json::from_value(json!({
        "name":"Library", "id":"library", "version":"1", "author":"", "kind":"blocks", "origin":"builtin",
        "grants":[], "min":[12,9], "default":[20,12], "max":[32,24], "state":{"kind":"ready"},
        "settings":[
            {"key":"sort","label":"Sort","kind":"choice","options":["title","artist","year"],"default":"title"},
            {"key":"controls","label":"Controls","kind":"toggle","default":false},
            {"key":"rows","label":"Rows","kind":"number","min":1,"max":5,"step":2,"default":3},
            {"key":"greeting","label":"Greeting","kind":"text","max":3,"default":""},
            {"key":"list","label":"List","kind":"choice","options":["a","b","c","d","e"],"default":"a"},
            {"key":"symbol","label":"Symbol","kind":"icon"},
            {"key":"tint","label":"Tint","kind":"color"},
            {"key":"picture","label":"Picture","kind":"picture"}
        ]
    }))
    .expect("installed widget");
    fake.set_widgets(WidgetsSlice {
        installed: vec![library],
        ..Default::default()
    });
    fake
}

fn open(cx: &mut TestAppContext, fake: Arc<FakeEngine>) -> &mut VisualTestContext {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&fake.slices().theme.borrow(), cx);
    });
    let (_, view) = cx.add_window_view(|window, cx| {
        let (_, lobby) = page(au_ui_kit::home(), fake, window, cx);
        Root::new(lobby, window, cx)
    });
    view.simulate_resize(size(px(1280.), px(720.)));
    view.simulate_accessibility_activation();
    paint(view);
    view
}

fn paint(v: &mut VisualTestContext) {
    v.run_until_parked();
    v.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn key(v: &mut VisualTestContext, keys: &str) {
    for k in keys.split(' ') {
        v.simulate_keystrokes(k);
        paint(v);
    }
}

fn bounds(v: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    v.debug_bounds(selector).expect(selector)
}

fn click(v: &mut VisualTestContext, selector: &'static str) {
    let at = bounds(v, selector).center();
    v.simulate_click(at, Modifiers::none());
    paint(v);
}

fn edits(fake: &FakeEngine) -> Vec<EditOp> {
    fake.intents()
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::Home(HomeIntent::Edit { op }) => Some(op),
            _ => None,
        })
        .collect()
}

fn replay(v: &mut VisualTestContext, fake: &FakeEngine, start: usize) -> Vec<Tile> {
    let mut home = (**fake.slices().home.borrow()).clone();
    let mut changed = Vec::new();
    for op in &edits(fake)[start..] {
        let EditOp::SetTile {
            layout: LayoutKind::Landscape,
            tile,
        } = op
        else {
            panic!("unexpected edit {op:?}")
        };
        home.doc = Arc::new(apply(&home.doc, op).expect("valid edit"));
        changed.push(tile.clone());
    }
    fake.set_home(home);
    paint(v);
    changed
}

#[gpui_kit::test]
fn second_press_then_choice(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e");
    click(v, "editor-one");
    assert!(v.debug_bounds("tile-setting-look").is_none());
    click(v, "editor-one");
    let tile = bounds(v, "editor-one");
    assert!(!bounds(v, "tile-setting-sort").intersects(&tile));
    click(v, "tile-setting-sort");
    let tiles = replay(v, &fake, 0);
    assert_eq!(tiles.len(), 1);
    assert_eq!(tiles[0].config, json!({"keep":1,"sort":"artist"}));
    click(v, "tile-setting-picture");
    assert_eq!(edits(&fake).len(), 1);
    click(v, "tile-setting-list");
    click(v, "tile-setting-option-4");
    assert_eq!(replay(v, &fake, 1)[0].config["list"], "e");
    click(v, "tile-setting-option-1");
    assert_eq!(replay(v, &fake, 2)[0].config["list"], "b");
    click(v, "editor-two");
    assert!(v.debug_bounds("tile-setting-look").is_none());
    key(v, "enter");
    assert!(v.debug_bounds("tile-setting-look").is_some());
    assert!(v.debug_bounds("tile-setting-sort").is_none());
}

#[gpui_kit::test]
fn keys_and_escape(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab f");
    assert_eq!(replay(v, &fake, 0)[0].config["sort"], "artist");
    assert!(v.debug_bounds("tile-setting-look").is_none());
    key(v, "enter tab space");
    assert_eq!(replay(v, &fake, 1)[0].config["controls"], true);
    key(v, "left enter");
    assert_eq!(replay(v, &fake, 2)[0].config["sort"], "year");
    key(v, "shift-tab enter");
    assert!(v.debug_bounds("tile-setting-skin").is_some());
    key(v, "escape");
    assert!(v.debug_bounds("tile-setting-skin").is_none());
    assert!(v.debug_bounds("tile-setting-look").is_some());
    key(v, "escape");
    assert!(v.debug_bounds("tile-setting-look").is_none());
    assert!(v.debug_bounds("editor-one").is_some());
    key(v, "tab f");
    assert_eq!(edits(&fake).len(), 3);
}

#[gpui_kit::test]
fn number_stops_at_both_ends(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab enter");
    for (i, (button, expected)) in [
        ("tile-setting-rows-plus", 5),
        ("tile-setting-rows-minus", 3),
        ("tile-setting-rows-minus", 1),
    ]
    .into_iter()
    .enumerate()
    {
        click(v, button);
        assert_eq!(replay(v, &fake, i)[0].config["rows"], expected);
        if expected != 3 {
            click(v, button);
            assert_eq!(edits(&fake).len(), i + 1);
        }
    }
}

#[gpui_kit::test]
fn text_cancel_accept_and_leave(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab enter");
    click(v, "tile-setting-greeting");
    key(v, "enter");
    assert!(edits(&fake).is_empty());
    click(v, "tile-setting-greeting");
    key(v, "e f escape");
    assert!(edits(&fake).is_empty());
    click(v, "tile-setting-greeting");
    key(v, "h e y a enter");
    assert_eq!(replay(v, &fake, 0)[0].config["greeting"], "hey");
    click(v, "tile-setting-greeting");
    key(v, "end backspace r");
    click(v, "editor-two");
    assert_eq!(replay(v, &fake, 1)[0].config["greeting"], "her");
    assert!(v.debug_bounds("tile-setting-input").is_none());
}

#[gpui_kit::test]
fn styling_and_reset(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab enter");
    click(v, "tile-setting-look");
    click(v, "tile-setting-colour-viz2");
    assert_eq!(replay(v, &fake, 0)[0].style.accent.as_deref(), Some("viz2"));
    click(v, "tile-setting-skin");
    assert_eq!(replay(v, &fake, 1)[0].style.accent, None);
    click(v, "tile-setting-ground-glass");
    let tiles = replay(v, &fake, 2);
    assert_eq!(tiles[0].style.frosted, Some(true));
    assert!(matches!(tiles[0].style.fill, Some(Paint::Solid(_))));
    click(v, "tile-setting-ground-skin");
    assert_eq!(replay(v, &fake, 3)[0].style, Default::default());
    click(v, "tile-setting-size-larger");
    assert_eq!(replay(v, &fake, 4)[0].style.text_scale, Some(1.2));
    click(v, "tile-setting-size-normal");
    assert_eq!(replay(v, &fake, 5)[0].style.text_scale, None);
}

#[gpui_kit::test]
fn fixed_or_locked(cx: &mut TestAppContext) {
    let fake = sample(true);
    let v = open(cx, fake.clone());
    key(v, "enter f");
    assert!(v.debug_bounds("tile-setting-look").is_none());
    key(v, "e");
    click(v, "editor-one");
    click(v, "editor-one");
    key(v, "enter f");
    assert!(v.debug_bounds("tile-setting-look").is_none());
    assert!(edits(&fake).is_empty());
}

#[gpui_kit::test]
fn group_look(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab");
    let second = bounds(v, "editor-two");
    v.simulate_click(
        second.center(),
        Modifiers {
            shift: true,
            ..Modifiers::none()
        },
    );
    key(v, "enter");
    assert!(v.debug_bounds("tile-setting-sort").is_none());
    click(v, "tile-setting-look");
    click(v, "tile-setting-colour-accent");
    let changed = replay(v, &fake, 0);
    assert_eq!(changed.len(), 2);
    assert_ne!(changed[0].id, changed[1].id);
    assert!(
        changed
            .iter()
            .all(|tile| tile.style.accent.as_deref() == Some("accent"))
    );
    click(v, "tile-setting-colour-accent");
    assert_eq!(edits(&fake).len(), 2);
}

#[gpui_kit::test]
fn narrow_view_and_drag(cx: &mut TestAppContext) {
    let v = open(cx, sample(false));
    v.simulate_resize(size(px(360.), px(640.)));
    key(v, "e tab enter");
    let tile = bounds(v, "editor-small");
    let minus = bounds(v, "tile-setting-rows-minus");
    let value = bounds(v, "tile-setting-rows");
    let plus = bounds(v, "tile-setting-rows-plus");
    assert_eq!(minus.origin.y, value.origin.y);
    assert_eq!(value.origin.y, plus.origin.y);
    assert!(minus.center().x < value.center().x && value.center().x < plus.center().x);
    let look = bounds(v, "tile-setting-look");
    assert!(!look.intersects(&tile));
    assert!(
        look.origin.x >= px(0.) && look.origin.y >= px(0.) && look.right() <= px(360.) && look.bottom() <= px(640.)
    );
    v.simulate_mouse_down(tile.center(), MouseButton::Left, Modifiers::none());
    v.simulate_mouse_move(
        tile.center() - point(px(40.), px(40.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    paint(v);
    assert!(v.debug_bounds("tile-setting-look").is_none());
    v.simulate_mouse_up(
        tile.center() - point(px(40.), px(40.)),
        MouseButton::Left,
        Modifiers::none(),
    );
}

#[gpui_kit::test]
fn icon_search_and_colour(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab enter");
    click(v, "tile-setting-symbol");
    key(v, "m u s i c tab enter");
    let first = IconName::all()
        .iter()
        .find(|icon| icon.name().contains("music"))
        .expect("music icon");
    assert_eq!(replay(v, &fake, 0)[0].config["symbol"], first.name());
    key(v, "escape");
    click(v, "tile-setting-tint");
    click(v, "tile-setting-colour-viz3");
    assert_eq!(replay(v, &fake, 1)[0].config["tint"], "viz3");
    click(v, "tile-setting-skin");
    assert!(replay(v, &fake, 2)[0].config.get("tint").is_none());
}

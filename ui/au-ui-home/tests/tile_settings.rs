//! Exercise settings through the same input route as the lobby.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod support;

use std::sync::Arc;

use au_contracts::engine::{EngineApi as _, HomeIntent, Intent, WidgetIntent, WidgetsSlice};
use au_contracts::home::{EditOp, HomeDoc, LayoutKind, Paint, Tile};
use au_contracts::widget::WidgetInfo;
use au_home::edit::apply;
use au_testkit::FakeEngine;
use au_ui_kit::{IconName, set_theme};
use gpui_kit::component::Root;
use gpui_kit::{
    Bounds, KeyUpEvent, Keystroke, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext, point, px, size,
};
use serde_json::json;
use support::{engine, fixture, page};

fn sample(locked: bool) -> Arc<FakeEngine> {
    let Ok(mut doc) = serde_json::from_value::<HomeDoc>(json!({
        "id":"local", "layouts":{
            "landscape":{"tiles":[
                {"id":"one","widget":"library","rect":[10,10,20,12],"locked":locked,"config":{"keep":1}},
                {"id":"two","widget":"clock","rect":[108,45,20,12]}
            ]},
            "portrait":{"tiles":[{"id":"small","widget":"library","rect":[62,130,20,12]}]}
        }
    })) else {
        panic!("lobby")
    };
    doc.skin = support::document().skin;
    let fake = engine(fixture(doc));
    let Ok(library) = serde_json::from_value::<WidgetInfo>(json!({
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
    })) else {
        panic!("installed widget")
    };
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
    view.simulate_resize(size(px(1600.), px(900.)));
    // Only a window in front tells its fields that they were left.
    view.update(|window, _| window.activate_window());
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
    let Some(bounds) = v.debug_bounds(selector) else {
        panic!("{selector}")
    };
    bounds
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
        let Ok(doc) = apply(&home.doc, op) else {
            panic!("invalid edit {op:?}")
        };
        home.doc = Arc::new(doc);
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
    assert!(v.debug_bounds("tile-settings").is_none());
    click(v, "editor-one");
    let tile = bounds(v, "editor-one");
    let card = bounds(v, "tile-settings");
    assert!(!card.intersects(&tile));
    assert_eq!(card.origin.x, tile.right() + px(14.));
    click(v, "tile-setting-sort");
    let tiles = replay(v, &fake, 0);
    assert_eq!(tiles.len(), 1);
    assert_eq!(tiles[0].config, json!({"keep":1,"sort":"artist"}));
    click(v, "tile-setting-picture");
    assert_eq!(edits(&fake).len(), 1);
    click(v, "tile-setting-list");
    key(v, "down down down down enter");
    assert_eq!(replay(v, &fake, 1)[0].config["list"], "e");
    click(v, "tile-setting-list");
    key(v, "up up up enter");
    assert_eq!(replay(v, &fake, 2)[0].config["list"], "b");
    assert_eq!(bounds(v, "tile-settings"), card);
    click(v, "editor-two");
    assert!(v.debug_bounds("tile-settings").is_none());
    key(v, "enter");
    assert!(v.debug_bounds("tile-setting-look").is_some());
    assert!(v.debug_bounds("tile-setting-sort").is_none());
    click(v, "tile-setting-close");
    assert!(v.debug_bounds("tile-settings").is_none());
}

#[gpui_kit::test]
fn keys_and_escape(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab f");
    assert_eq!(replay(v, &fake, 0)[0].config["sort"], "artist");
    assert!(v.debug_bounds("tile-settings").is_none());
    key(v, "enter tab tab space");
    v.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("space").expect("a key"),
    });
    paint(v);
    assert_eq!(replay(v, &fake, 1)[0].config["controls"], true);
    key(v, "shift-tab right");
    assert_eq!(replay(v, &fake, 2)[0].config["sort"], "year");
    assert!(v.debug_bounds("tile-setting-look-accent-0").is_some());
    key(v, "escape");
    assert!(v.debug_bounds("tile-setting-look-accent-0").is_none());
    assert!(v.debug_bounds("tile-settings").is_none());
    assert!(v.debug_bounds("editor-one").is_some());
    key(v, "tab f");
    assert_eq!(edits(&fake).len(), 3);
}

#[gpui_kit::test]
fn number_stops_at_both_ends(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab enter tab tab tab");
    for (i, (arrow, expected)) in [("right", 5), ("left", 3), ("left", 1)].into_iter().enumerate() {
        key(v, arrow);
        let changed = replay(v, &fake, i);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].config["rows"], expected);
        if expected != 3 {
            key(v, arrow);
            assert_eq!(edits(&fake).len(), i + 1);
        }
    }
}

#[gpui_kit::test]
fn one_edit_per_drag(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab enter");
    let card = bounds(v, "tile-settings");
    let track = bounds(v, "tile-setting-rows");
    let at = |x: f32| point(track.origin.x + track.size.width * x, track.center().y);
    v.simulate_mouse_down(at(0.08), MouseButton::Left, Modifiers::none());
    for fraction in [0.22, 0.48, 0.79, 0.97] {
        v.simulate_mouse_move(at(fraction), MouseButton::Left, Modifiers::none());
        paint(v);
        assert!(edits(&fake).is_empty());
        assert_eq!(bounds(v, "tile-settings"), card);
    }
    assert_eq!(
        last_mount(&fake)["rows"],
        5,
        "preview reached the widget before release"
    );
    v.simulate_mouse_up(at(0.97), MouseButton::Left, Modifiers::none());
    paint(v);
    let changed = replay(v, &fake, 0);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].config, json!({"keep":1,"rows":5}));
    assert_eq!(bounds(v, "tile-settings"), card);
}

fn last_mount(fake: &FakeEngine) -> serde_json::Value {
    fake.intents()
        .into_iter()
        .rev()
        .find_map(|intent| match intent {
            Intent::Widget(WidgetIntent::Mount { instance, config, .. }) if instance == "one" => Some(config),
            _ => None,
        })
        .expect("mounted tile")
}

#[gpui_kit::test]
fn cancelling_a_slider_restores_the_widget_without_an_edit(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab enter");
    let track = bounds(v, "tile-setting-rows");
    let end = point(track.right() - px(2.), track.center().y);
    v.simulate_mouse_down(track.center(), MouseButton::Left, Modifiers::none());
    // The first movement only begins the drag.
    for x in [track.center().x + px(6.), end.x] {
        v.simulate_mouse_move(point(x, end.y), MouseButton::Left, Modifiers::none());
        paint(v);
    }
    assert_eq!(last_mount(&fake)["rows"], 5);
    key(v, "escape");
    v.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    paint(v);
    assert_eq!(last_mount(&fake), json!({"keep":1}));
    assert!(edits(&fake).is_empty());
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
    assert!(v.debug_bounds("tile-settings").is_none());
    key(v, "enter");
    click(v, "tile-setting-greeting");
    key(v, "h e y a enter");
    assert_eq!(replay(v, &fake, 0)[0].config["greeting"], "hey");
    click(v, "tile-setting-greeting");
    key(v, "end backspace r");
    click(v, "editor-two");
    assert_eq!(replay(v, &fake, 1)[0].config["greeting"], "her");
    assert_eq!(edits(&fake).len(), 2);
    assert!(v.debug_bounds("tile-setting-greeting").is_none());
}

#[gpui_kit::test]
fn blur_saves_before_the_next_control(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab enter");
    click(v, "tile-setting-greeting");
    key(v, "h i tab");
    let changed = replay(v, &fake, 0);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].config["greeting"], "hi");
    click(v, "tile-setting-controls");
    let changed = replay(v, &fake, 1);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].config, json!({"keep":1,"controls":true,"greeting":"hi"}));
    click(v, "tile-setting-controls");
    assert_eq!(replay(v, &fake, 2)[0].config["controls"], false);
}

#[gpui_kit::test]
fn font_and_background_belong_to_one_tile(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab enter");
    click(v, "tile-setting-look-font");
    key(v, "down enter");
    let first = replay(v, &fake, 0);
    assert_eq!(first[0].style.font, Some(Default::default()));
    click(v, "tile-setting-look-picture");
    key(v, "down enter");
    let next = replay(v, &fake, 1);
    assert_eq!(next[0].style.picture, Some(au_contracts::home::ArtRef::Cover));
    assert_eq!(next[0].style.font, first[0].style.font);
    assert_eq!(next[0].id, "one");
    assert_eq!(next[0].config, json!({"keep":1}));
    click(v, "tile-setting-look-font");
    key(v, "up enter");
    assert_eq!(replay(v, &fake, 2)[0].style.font, None);
}

#[gpui_kit::test]
fn retry_a_picture_without_editing_the_tile(cx: &mut TestAppContext) {
    use au_contracts::home::{ArtProblem, ArtRef, ArtState};
    let fake = sample(false);
    let mut home = (**fake.slices().home.borrow()).clone();
    Arc::make_mut(&mut home.doc).layouts.landscape.tiles[0].style.picture = Some(ArtRef::File {
        path: "missing.png".into(),
    });
    home.pictures.insert(
        "one".into(),
        ArtState::Fallback {
            id: "dawn-relay".into(),
            reason: ArtProblem::NotFound,
        },
    );
    fake.set_home(home);
    let v = open(cx, fake.clone());
    key(v, "e tab enter");
    click(v, "tile-setting-look-picture");
    key(v, "down enter");
    assert!(fake.intents().contains(&Intent::Home(HomeIntent::RetryArt)));
    assert!(edits(&fake).is_empty());
}

#[gpui_kit::test]
fn a_gif_can_replace_the_tile_background(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab enter");
    click(v, "tile-setting-look-picture");
    key(v, "down down enter");
    v.simulate_path_prompt_response(|_| Some(vec!["paper.gif".into()]));
    paint(v);
    let changed = replay(v, &fake, 0);
    assert!(
        matches!(&changed[0].style.picture, Some(au_contracts::home::ArtRef::File { path }) if path == "paper.gif")
    );
}

#[gpui_kit::test]
fn a_gif_can_replace_the_emblem_without_sending_a_path_to_the_widget(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab enter");
    click(v, "tile-setting-look-emblem");
    key(v, "down enter");
    v.simulate_path_prompt_response(|_| Some(vec!["sign.gif".into()]));
    paint(v);
    let changed = replay(v, &fake, 0);
    assert_eq!(changed.len(), 1);
    assert!(matches!(&changed[0].style.picture, Some(au_contracts::home::ArtRef::File { path }) if path == "sign.gif"));
    assert_eq!(changed[0].config, json!({"keep":1,"aurestia.emblem":"@picture"}));
    for intent in fake.intents() {
        if let Intent::Widget(WidgetIntent::Mount { instance, config, .. }) = intent
            && instance == "one"
        {
            assert_eq!(config, json!({"keep":1}));
        }
    }
    click(v, "tile-setting-look-picture");
    key(v, "up up enter");
    let cleared = replay(v, &fake, 1);
    assert!(cleared[0].style.picture.is_none());
    assert_eq!(cleared[0].config, json!({"keep":1}));
}

#[gpui_kit::test]
fn styling_and_reset(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e tab enter");
    click(v, "tile-setting-look-accent-3");
    assert_eq!(replay(v, &fake, 0)[0].style.accent.as_deref(), Some("viz2"));
    click(v, "tile-setting-look-accent-0");
    assert_eq!(replay(v, &fake, 1)[0].style.accent, None);
    click(v, "tile-setting-look-ground");
    key(v, "down enter");
    let tiles = replay(v, &fake, 2);
    assert_eq!(tiles[0].style.frosted, Some(true));
    assert!(matches!(tiles[0].style.fill, Some(Paint::Solid(_))));
    click(v, "tile-setting-look-ground");
    key(v, "up enter");
    assert_eq!(replay(v, &fake, 3)[0].style, Default::default());
    let size = bounds(v, "tile-setting-look-size");
    v.simulate_click(point(size.right() - px(20.), size.center().y), Modifiers::none());
    paint(v);
    assert_eq!(replay(v, &fake, 4)[0].style.text_scale, Some(1.2));
    click(v, "tile-setting-look-size");
    assert_eq!(replay(v, &fake, 5)[0].style.text_scale, None);
    click(v, "tile-setting-controls");
    assert_eq!(replay(v, &fake, 6)[0].config["controls"], true);
    click(v, "tile-setting-look-accent-5");
    assert_eq!(replay(v, &fake, 7)[0].style.accent.as_deref(), Some("#91B798"));
    click(v, "tile-setting-reset");
    let changed = replay(v, &fake, 8);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].config, json!({}));
    assert_eq!(changed[0].style, Default::default());
    click(v, "tile-setting-reset");
    assert_eq!(edits(&fake).len(), 9);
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
    let mut widgets = (**fake.slices().widgets.borrow()).clone();
    let mut clock = widgets.installed[0].clone();
    clock.id.0 = "clock".into();
    clock.settings.retain(|f| f.key == "controls");
    widgets.installed.push(clock);
    fake.set_widgets(widgets);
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
    assert!(v.debug_bounds("tile-setting-reset").is_none());
    assert!(v.debug_bounds("tile-setting-look").is_some());
    click(v, "tile-setting-look-accent-1");
    let changed = replay(v, &fake, 0);
    assert_eq!(changed.len(), 2);
    assert_ne!(changed[0].id, changed[1].id);
    assert!(
        changed
            .iter()
            .all(|tile| tile.style.accent.as_deref() == Some("accent"))
    );
    click(v, "tile-setting-look-accent-1");
    assert_eq!(edits(&fake).len(), 2);
    click(v, "tile-setting-controls");
    let changed = replay(v, &fake, 2);
    assert_eq!(changed.len(), 2);
    assert_ne!(changed[0].id, changed[1].id);
    assert!(changed.iter().all(|tile| tile.config["controls"] == true));
}

#[gpui_kit::test]
fn narrow_view_and_drag(cx: &mut TestAppContext) {
    let v = open(cx, sample(false));
    v.simulate_resize(size(px(360.), px(640.)));
    key(v, "e tab enter");
    let tile = bounds(v, "editor-small");
    let track = bounds(v, "tile-setting-rows");
    let value = bounds(v, "tile-setting-rows-value");
    assert!((track.center().y - value.center().y).abs() <= px(1.));
    assert!(track.right() < value.origin.x);
    let card = bounds(v, "tile-settings");
    assert!(!card.intersects(&tile));
    assert!(
        card.origin.x >= px(0.) && card.origin.y >= px(0.) && card.right() <= px(360.) && card.bottom() <= px(640.)
    );
    assert!(card.size.height <= px(520.));
    key(v, "shift-tab");
    assert!(card.contains(&bounds(v, "tile-setting-look-opacity").center()));
    v.simulate_mouse_down(tile.center(), MouseButton::Left, Modifiers::none());
    v.simulate_mouse_move(
        tile.center() - point(px(40.), px(40.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    paint(v);
    assert!(v.debug_bounds("tile-settings").is_none());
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
    key(v, "m u s i c enter");
    let first = IconName::all()
        .iter()
        .find(|icon| icon.name().contains("music"))
        .expect("music icon");
    assert_eq!(replay(v, &fake, 0)[0].config["symbol"], first.name());
    click(v, "tile-setting-tint-4");
    assert_eq!(replay(v, &fake, 1)[0].config["tint"], "viz3");
    click(v, "tile-setting-tint-0");
    assert!(replay(v, &fake, 2)[0].config.get("tint").is_none());
}

#[gpui_kit::test]
fn card_fits_at_corners_and_centre(cx: &mut TestAppContext) {
    let fake = sample(false);
    let v = open(cx, fake.clone());
    key(v, "e");
    for (width, height) in [(1000., 640.), (1600., 900.)] {
        v.simulate_resize(size(px(width), px(height)));
        for (x, y) in [(0., 0.), (140., 0.), (0., 78.), (140., 78.), (70., 39.)] {
            let mut home = (**fake.slices().home.borrow()).clone();
            let layout = &mut Arc::make_mut(&mut home.doc).layouts.landscape;
            layout.tiles.truncate(1);
            layout.tiles[0].rect.x = x;
            layout.tiles[0].rect.y = y;
            fake.set_home(home);
            paint(v);
            key(v, "tab enter");
            let tile = bounds(v, "editor-one");
            let card = bounds(v, "tile-settings");
            assert_eq!(card.size.width, px(340.));
            assert!(card.size.height <= px(height - 120.));
            assert!(card.origin.x >= px(0.) && card.origin.y >= px(0.));
            assert!(card.right() <= px(width) && card.bottom() <= px(height));
            assert!(!card.intersects(&tile), "{card:?} overlaps {tile:?}");
            key(v, "escape escape");
        }
    }
    assert!(edits(&fake).is_empty());
}

#[gpui_kit::test]
fn visualizer_rows_follow_style_and_tips(cx: &mut TestAppContext) {
    let fake = sample(false);
    let mut widgets = (**fake.slices().widgets.borrow()).clone();
    let info = &mut widgets.installed[0];
    info.id.0 = "visualizer".into();
    info.settings = serde_json::from_value(json!([
        {"key":"style","label":"Style","kind":"choice","options":["bars","ring","wave"],"default":"bars"},
        {"key":"tips","label":"Tips","kind":"toggle","default":false},
        {"key":"tipSize","label":"Tip size %","kind":"number","min":50,"max":400,"step":10,"default":100},
        {"key":"hole","label":"Hole %","kind":"number","min":40,"max":160,"step":5,"default":100},
        {"key":"bars","label":"Bars","kind":"number","min":8,"max":128,"step":1,"default":32},
        {"key":"rounding","label":"Rounding %","kind":"number","default":50},
        {"key":"echo","label":"Echo","kind":"toggle","default":false}
    ]))
    .expect("visualizer fields");
    fake.set_widgets(widgets);
    let mut home = (**fake.slices().home.borrow()).clone();
    let tile = &mut Arc::make_mut(&mut home.doc).layouts.landscape.tiles[0];
    tile.widget = "visualizer".into();
    tile.rect.h = 10.;
    fake.set_home(home);
    let v = open(cx, fake.clone());
    key(v, "e tab enter");
    let origin = bounds(v, "tile-settings").origin;
    assert!(v.debug_bounds("tile-setting-warning").is_some());
    assert!(v.debug_bounds("tile-setting-rounding").is_some());
    assert!(v.debug_bounds("tile-setting-bars").is_some());
    assert!(v.debug_bounds("tile-setting-tipSize").is_none());
    assert!(v.debug_bounds("tile-setting-hole").is_none());
    assert!(v.debug_bounds("tile-setting-echo").is_none());
    click(v, "tile-setting-tips");
    assert_eq!(replay(v, &fake, 0)[0].config["tips"], true);
    assert!(v.debug_bounds("tile-setting-tipSize").is_some());
    click(v, "tile-setting-style");
    assert_eq!(replay(v, &fake, 1)[0].config["style"], "ring");
    assert!(v.debug_bounds("tile-setting-tipSize").is_some());
    assert!(v.debug_bounds("tile-setting-rounding").is_none());
    assert!(v.debug_bounds("tile-setting-hole").is_some());
    assert!(v.debug_bounds("tile-setting-echo").is_some());
    assert_eq!(bounds(v, "tile-settings").origin, origin);
    let style = bounds(v, "tile-setting-style");
    v.simulate_click(point(style.right() - px(20.), style.center().y), Modifiers::none());
    paint(v);
    assert_eq!(replay(v, &fake, 2)[0].config["style"], "wave");
    assert!(v.debug_bounds("tile-setting-style").is_some());
    assert!(v.debug_bounds("tile-setting-bars").is_none());
    assert!(v.debug_bounds("tile-setting-tips").is_none());
    assert!(v.debug_bounds("tile-setting-tipSize").is_none());
    assert!(v.debug_bounds("tile-setting-hole").is_none());
    assert!(v.debug_bounds("tile-setting-echo").is_some());
    assert_eq!(bounds(v, "tile-settings").origin, origin);
}

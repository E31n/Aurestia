//! The All lobbies page: grid of miniature cards, rename, duplicate, new lobby, and undoable delete.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod support;

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{EngineApi as _, HomeIntent, Intent, Query, QueryResult};
use au_contracts::home::{ArtState, HomeDoc, LobbyPreview, PresetSummary};
use au_contracts::ids::PresetId;
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{shot, theme};
use au_ui_kit::{UiCx, set_theme};
use gpui_kit::component::Root;
use gpui_kit::{Bounds, Modifiers, Pixels, Point, TestAppContext, VisualTestContext, px, size};
use serde_json::json;
use support::{document, engine, fixture, page};

fn presets() -> Vec<PresetSummary> {
    vec![
        PresetSummary {
            id: PresetId(1),
            name: "Signal Lobby".into(),
            builtin: true,
            active: true,
            skin: "aurestia.signal".into(),
        },
        PresetSummary {
            id: PresetId(2),
            name: "Late night".into(),
            builtin: false,
            active: false,
            skin: "aurestia.signal".into(),
        },
        PresetSummary {
            id: PresetId(3),
            name: "Morning".into(),
            builtin: false,
            active: false,
            skin: "aurestia.signal".into(),
        },
    ]
}

fn calm_doc(id: &str, name: &str, tiles: serde_json::Value) -> HomeDoc {
    serde_json::from_value(json!({
        "schema": 1,
        "id": id,
        "name": name,
        "scene": { "art": { "kind": "builtin", "id": "dawn-relay" }, "fit": "cover", "dim": 0.1 },
        "skin": { "id": "aurestia.signal", "accent": "auto" },
        "layouts": { "landscape": { "tiles": tiles } }
    }))
    .expect("lobby document")
}

fn preview_for(id: PresetId) -> LobbyPreview {
    let doc = match id.0 {
        1 => document(),
        2 => calm_doc(
            "late-night",
            "Late night",
            json!([
                { "id": "np", "widget": "now-playing", "rect": [12, 16, 72, 26] },
                { "id": "lib", "widget": "library", "rect": [12, 48, 34, 24] },
                { "id": "pl", "widget": "playlists", "rect": [50, 48, 34, 24] },
                { "id": "radio", "widget": "radio", "rect": [96, 16, 52, 56] }
            ]),
        ),
        _ => calm_doc(
            "morning",
            "Morning",
            json!([
                { "id": "np", "widget": "now-playing", "rect": [44, 14, 72, 28] },
                { "id": "mix", "widget": "mixes", "rect": [44, 48, 34, 22] },
                { "id": "dl", "widget": "downloads", "rect": [82, 48, 34, 22] }
            ]),
        ),
    };
    let loading = || ArtState::Loading {
        fallback: "dawn-relay".into(),
    };
    LobbyPreview {
        doc,
        scene: loading(),
        hero: loading(),
    }
}

fn sample(mode: ThemeMode) -> Arc<FakeEngine> {
    let list = presets();
    let mut home = fixture(document());
    home.presets = list.clone();
    let fake = engine(home);
    fake.set_theme(theme(mode));
    for preset in list {
        fake.answer(
            Query::Lobby { preset: preset.id },
            QueryResult::Lobby(Box::new(preview_for(preset.id))),
        );
    }
    fake
}

fn route() -> Route {
    Route {
        kind: RouteKind::Customise,
        id: None,
        text: None,
    }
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
        let (ui, page) = page(route(), fake, window, cx);
        shared = Some(ui);
        Root::new(page, window, cx)
    });
    view.simulate_resize(size(px(1280.), px(800.)));
    view.simulate_accessibility_activation();
    paint(view);
    (shared.expect("opened"), view)
}

fn labels(view: &mut VisualTestContext) -> String {
    paint(view);
    view.update(|window, _| window.debug_a11y_tree_json()).expect("tree")
}

fn bounds(view: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    paint(view);
    view.debug_bounds(name).expect(name)
}

fn hover(view: &mut VisualTestContext, at: Point<Pixels>) {
    view.simulate_mouse_move(at, None, Modifiers::none());
    paint(view);
}

fn click(view: &mut VisualTestContext, at: Point<Pixels>) {
    view.simulate_click(at, Modifiers::none());
    paint(view);
}

fn keys(view: &mut VisualTestContext, sequence: &str) {
    for key in sequence.split(' ') {
        view.simulate_keystrokes(key);
        paint(view);
    }
}

#[gpui_kit::test]
fn all_lobbies_are_there(cx: &mut TestAppContext) {
    let fake = sample(ThemeMode::Dark);
    let (_, v) = open(cx, fake);
    let tree = labels(v);
    for name in ["Signal Lobby", "Late night", "Morning"] {
        assert!(tree.contains(name), "missing {name} in {tree}");
    }
    assert!(tree.contains("In use"), "missing active badge in {tree}");
    assert!(v.debug_bounds("lobby-card-1").is_some());
    assert!(v.debug_bounds("lobby-card-2").is_some());
    assert!(v.debug_bounds("lobby-card-3").is_some());
}

#[gpui_kit::test]
fn gallery_uses_widget_icons_for_skin_emblems_and_picture_overrides(cx: &mut TestAppContext) {
    let mut doc = calm_doc(
        "active",
        "Active",
        json!([
            { "id": "mix", "widget": "mixes", "rect": [12, 16, 34, 24] },
            { "id": "fav", "widget": "favourites", "rect": [50, 16, 34, 24],
              "config": { "aurestia.emblem": "@picture" } },
            { "id": "custom", "widget": "custom", "rect": [88, 16, 34, 24] }
        ]),
    );
    doc.skin.id = "aurestia.samizdat".into();
    let mut home = fixture(doc);
    home.pictures.insert(
        "fav".into(),
        ArtState::Ready {
            path: String::new(),
            width: 32,
            height: 32,
            moving: false,
            page: None,
        },
    );
    let mut other = preview_for(PresetId(2));
    other.doc.skin.id = "aurestia.radiograph".into();
    home.presets = presets();
    home.presets.truncate(2);
    home.presets[0].skin = home.doc.skin.id.clone();
    home.presets[1].builtin = true;
    home.presets[1].skin = other.doc.skin.id.clone();
    let fake = engine(home);
    fake.answer(
        Query::Lobby { preset: PresetId(2) },
        QueryResult::Lobby(Box::new(other)),
    );

    let (_, view) = open(cx, fake);
    paint(view);
    for selector in [
        "lobby-icon-stars-minimalistic",
        "lobby-icon-heart",
        "lobby-icon-widget",
        "lobby-icon-library",
        "lobby-icon-playlist",
        "lobby-icon-radio",
        "lobby-cover",
    ] {
        assert!(view.debug_bounds(selector).is_some(), "missing {selector}");
    }
}

#[gpui_kit::test]
fn own_copies_have_a_separate_row_and_actions_without_hover(cx: &mut TestAppContext) {
    let (_, view) = open(cx, sample(ThemeMode::Dark));
    let mine = bounds(view, "lobby-card-2");
    assert_eq!(mine.origin.y, bounds(view, "lobby-card-3").origin.y);
    assert!(mine.bottom() < bounds(view, "lobby-card-1").origin.y);
    assert!(view.debug_bounds("lobby-rename-2").is_some());
    assert!(view.debug_bounds("lobby-share-2").is_some());
    assert!(view.debug_bounds("lobby-delete-2").is_some());
    view.simulate_resize(size(px(360.), px(640.)));
    let phone = bounds(view, "lobby-card-2");
    assert!(phone.size.width >= px(300.) && phone.right() <= px(360.));
    assert!(phone.bottom() < bounds(view, "lobby-card-3").origin.y);
}

#[gpui_kit::test]
fn a_press_opens_it(cx: &mut TestAppContext) {
    let fake = sample(ThemeMode::Dark);
    let (ui, v) = open(cx, fake.clone());
    let target = bounds(v, "lobby-card-2").center();
    click(v, target);
    assert_eq!(
        fake.intents(),
        vec![Intent::Home(HomeIntent::Apply { preset: PresetId(2) })]
    );
    v.update(|_, cx| {
        assert_eq!(ui.nav.current(cx).kind, RouteKind::Home);
    });
}

#[gpui_kit::test]
fn inspect_before_import_and_grant_only_selected_access(cx: &mut TestAppContext) {
    use au_contracts::engine::FileInput;
    use au_contracts::home::PackReview;
    use au_contracts::widget::Permission;
    let fake = sample(ThemeMode::Dark);
    let (_, view) = open(cx, fake.clone());
    let at = bounds(view, "lobbies-import").center();
    click(view, at);
    view.simulate_path_prompt_response(|_| Some(vec!["dusk.aurx".into()]));
    paint(view);
    assert_eq!(
        fake.intents(),
        [Intent::Home(HomeIntent::ImportPack {
            file: FileInput::Path("dusk.aurx".into()),
        })]
    );
    let mut home = (**fake.slices().home.borrow()).clone();
    home.pending_import = Some(PackReview {
        id: "reviewed".into(),
        name: "Dusk".into(),
        author: "Author".into(),
        license: "CC0".into(),
        art_hosts: vec!["example.invalid".into()],
        widgets: vec![],
        actions: vec![],
        wants: vec![Permission::Storage],
        has_skin: true,
        warnings: vec![],
    });
    fake.set_home(home);
    paint(view);
    assert_eq!(fake.intents().len(), 1);
    let storage = bounds(view, "pack-option-0").center();
    click(view, storage);
    let confirm = bounds(view, "pack-confirm").center();
    click(view, confirm);
    assert_eq!(
        fake.intents().last(),
        Some(&Intent::Home(HomeIntent::ConfirmImport {
            review: "reviewed".into(),
            grants: vec![Permission::Storage],
            allow_hosts: vec![],
        }))
    );
}

#[gpui_kit::test]
fn the_file_of_an_installed_lobby_is_kept_or_deleted(cx: &mut TestAppContext) {
    use au_contracts::home::PackReview;
    use au_contracts::widget::Permission;
    let fake = sample(ThemeMode::Dark);
    let (_, view) = open(cx, fake.clone());
    let file = std::env::temp_dir().join(format!("aurestia-lobby-{}.aurx", std::process::id()));
    let review = PackReview {
        id: "reviewed".into(),
        name: "Dusk".into(),
        author: String::new(),
        license: String::new(),
        art_hosts: vec!["cdn.jsdelivr.net".into(), "example.invalid".into()],
        widgets: vec![],
        actions: vec![serde_json::from_value(json!({"name":"app.open","args":{"page":"queue"}})).expect("action")],
        wants: vec![Permission::Do { area: "app".into() }],
        has_skin: false,
        warnings: vec![],
    };
    for (choice, stays) in [("lobby-file-keep", true), ("lobby-file-delete", false)] {
        std::fs::write(&file, "lobby").expect("file");
        view.update(|_, cx| au_ui_home::customise::open_lobby(file.clone(), cx));
        paint(view);
        let empty = (**fake.slices().home.borrow()).clone();
        let mut home = empty.clone();
        home.pending_import = Some(review.clone());
        fake.set_home(home);
        paint(view);
        let confirm = bounds(view, "pack-confirm").center();
        click(view, confirm);
        // Its tiles may open pages, and only the host that the lobbies of the app use as well is allowed by itself.
        assert_eq!(
            fake.intents().last(),
            Some(&Intent::Home(HomeIntent::ConfirmImport {
                review: "reviewed".into(),
                grants: vec![Permission::Do { area: "app".into() }],
                allow_hosts: vec!["cdn.jsdelivr.net".into()],
            }))
        );
        assert!(view.debug_bounds(choice).is_none(), "not before it is installed");
        fake.set_home(empty);
        paint(view);
        let button = bounds(view, choice).center();
        click(view, button);
        paint(view);
        assert_eq!(file.exists(), stays);
        assert!(view.debug_bounds(choice).is_none());
    }
}

#[gpui_kit::test]
fn failed_preview_retries_without_leaving_the_gallery(cx: &mut TestAppContext) {
    use au_contracts::error::{CoreError, ErrorCode};
    let fake = sample(ThemeMode::Dark);
    let query = Query::Lobby { preset: PresetId(2) };
    fake.refuse(query.clone(), CoreError::new(ErrorCode::NotFound, "missing"));
    let (ui, view) = open(cx, fake.clone());
    paint(view);
    let at = bounds(view, "lobby-card-2").center();
    assert!(view.debug_bounds("lobby-duplicate-2").is_none());
    fake.answer(query, QueryResult::Lobby(Box::new(preview_for(PresetId(2)))));
    click(view, at);
    paint(view);
    assert!(fake.intents().is_empty());
    assert!(view.debug_bounds("lobby-duplicate-2").is_some());
    view.update(|_, cx| assert_eq!(ui.nav.current(cx).kind, RouteKind::Customise));
}

#[gpui_kit::test]
fn rename_in_place(cx: &mut TestAppContext) {
    let fake = sample(ThemeMode::Dark);
    let (_, v) = open(cx, fake.clone());
    let card = bounds(v, "lobby-card-2").center();
    hover(v, card);
    let rename = bounds(v, "lobby-rename-2").center();
    click(v, rename);
    assert!(v.debug_bounds("lobby-rename-input-2").is_some());
    keys(v, "escape");
    assert!(v.debug_bounds("lobby-rename-input-2").is_none());
    assert!(fake.intents().is_empty());

    hover(v, card);
    let rename = bounds(v, "lobby-rename-2").center();
    click(v, rename);
    keys(v, "ctrl-a backspace");
    v.simulate_input("Quiet room");
    paint(v);
    keys(v, "enter");
    assert_eq!(
        fake.intents(),
        vec![Intent::Home(HomeIntent::Rename {
            preset: PresetId(2),
            name: "Quiet room".into(),
        })]
    );
}

#[gpui_kit::test]
fn duplicate(cx: &mut TestAppContext) {
    let fake = sample(ThemeMode::Dark);
    let (_, v) = open(cx, fake.clone());
    let card = bounds(v, "lobby-card-2").center();
    hover(v, card);
    let dup = bounds(v, "lobby-duplicate-2").center();
    click(v, dup);
    assert_eq!(
        fake.intents(),
        vec![
            Intent::Home(HomeIntent::Apply { preset: PresetId(2) }),
            Intent::Home(HomeIntent::SaveAs {
                name: "Late night 2".into(),
            }),
        ]
    );
}

#[gpui_kit::test]
fn new_lobby(cx: &mut TestAppContext) {
    let fake = sample(ThemeMode::Dark);
    let (ui, v) = open(cx, fake.clone());
    let new_btn = bounds(v, "lobbies-new").center();
    click(v, new_btn);
    assert_eq!(
        fake.intents(),
        vec![Intent::Home(HomeIntent::SaveAs {
            name: "My lobby".into(),
        })]
    );
    v.update(|_, cx| {
        assert_eq!(ui.nav.current(cx).kind, RouteKind::Home);
    });
}

#[gpui_kit::test]
fn delete_waits_for_undo(cx: &mut TestAppContext) {
    let fake = sample(ThemeMode::Dark);
    let (_, v) = open(cx, fake.clone());
    let card = bounds(v, "lobby-card-2").center();
    hover(v, card);
    let del = bounds(v, "lobby-delete-2").center();
    click(v, del);
    assert!(v.debug_bounds("lobby-card-2").is_none());
    assert!(labels(v).contains("Deleted Late night"));
    v.executor().advance_clock(Duration::from_millis(5900));
    paint(v);
    assert!(fake.intents().is_empty());

    let undo = bounds(v, "lobbies-undo").center();
    click(v, undo);
    assert!(v.debug_bounds("lobby-card-2").is_some());
    v.executor().advance_clock(Duration::from_secs(7));
    paint(v);
    assert!(fake.intents().is_empty());

    let card = bounds(v, "lobby-card-2").center();
    hover(v, card);
    let del = bounds(v, "lobby-delete-2").center();
    click(v, del);
    v.executor().advance_clock(Duration::from_millis(5900));
    paint(v);
    assert!(fake.intents().is_empty());
    v.executor().advance_clock(Duration::from_millis(200));
    paint(v);
    assert_eq!(
        fake.intents(),
        vec![Intent::Home(HomeIntent::Delete { preset: PresetId(2) })]
    );
    assert!(v.debug_bounds("lobbies-undo-bar").is_none());
}

#[gpui_kit::test]
fn built_in_ones_stay(cx: &mut TestAppContext) {
    let fake = sample(ThemeMode::Dark);
    let (_, v) = open(cx, fake);
    let card = bounds(v, "lobby-card-1").center();
    hover(v, card);
    assert!(v.debug_bounds("lobby-duplicate-1").is_some());
    assert!(v.debug_bounds("lobby-rename-1").is_none());
    assert!(v.debug_bounds("lobby-delete-1").is_none());
}

#[test]
fn pictures() {
    std::fs::create_dir_all(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/shots/customise"))
        .expect("folder");
    shot(
        "customise/wide",
        size(px(1280.), px(800.)),
        ThemeMode::Dark,
        |window, cx| page(route(), sample(ThemeMode::Dark), window, cx).1,
    );
    shot(
        "customise/phone",
        size(px(412.), px(915.)),
        ThemeMode::Dark,
        |window, cx| page(route(), sample(ThemeMode::Dark), window, cx).1,
    );
    shot(
        "customise/light",
        size(px(1280.), px(800.)),
        ThemeMode::Light,
        |window, cx| page(route(), sample(ThemeMode::Light), window, cx).1,
    );
}

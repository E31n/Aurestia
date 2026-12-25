//! Reading and checking a lobby document.
#![cfg(test)]

use au_contracts::error::ErrorCode;
use au_contracts::home::{HomeDoc, Rect, Variant};
use au_home::doc::{open, validate};
use serde_json::{Value, json};

const EPS: f32 = 0.001;

fn signal_lobby() -> Value {
    serde_json::from_str(include_str!("../../../plan/contracts/golden/signal-lobby.json"))
        .expect("the reference lobby reads")
}

fn paths(notes: &[au_contracts::json::Problem]) -> Vec<&str> {
    notes.iter().map(|note| note.path.as_str()).collect()
}

fn assert_close(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= EPS,
        "{what}: got {actual}, expected {expected}"
    );
}

#[test]
fn out_of_range_is_clamped_and_noted() {
    let value = json!({
        "schema": 1,
        "scene": { "focal": [-0.2, 1.4] },
        "hero": { "art": { "kind": "builtin", "id": "muse-01" }, "anchor": [1.2, -0.5] },
        "layouts": {
            "landscape": { "tiles": [
                { "id": "a", "widget": "clock", "rect": [-4, 100, 2, 200],
                  "style": { "opacity": 2.0, "textScale": 0.1, "cornerSize": -3.0, "pad": 40.0,
                             "lean": [[0, -9], [1, 1], [0, 0], [20, 0]] } },
                { "id": "b", "widget": "clock", "rect": [150, 80, 20, 20],
                  "style": { "opacity": 0.05, "textScale": 9.0, "cornerSize": 30.0, "pad": -2.0 } }
            ] },
            "portrait": { "tiles": [
                { "id": "p", "widget": "clock", "rect": [80, 150, 1, 1] }
            ] }
        }
    });

    let raw: HomeDoc = serde_json::from_value(value.clone()).expect("the raw document reads");
    let fixed = validate(&raw);
    let opened = open(value).expect("the document opens");

    assert_eq!(opened.doc, fixed.doc);
    assert_eq!(opened.notes, fixed.notes);
    assert!(opened.copy_on_edit, "fixing the document keeps the original JSON");

    let landscape = &opened.doc.layouts.landscape.tiles;
    assert_eq!(
        landscape[0].rect,
        Rect {
            x: 0.0,
            y: 0.0,
            w: 6.0,
            h: 90.0
        }
    );
    assert_eq!(
        landscape[1].rect,
        Rect {
            x: 140.0,
            y: 70.0,
            w: 20.0,
            h: 20.0
        }
    );
    assert_eq!(landscape[0].style.opacity, Some(1.0));
    assert_eq!(landscape[0].style.text_scale, Some(0.5));
    assert_eq!(landscape[0].style.corner_size, Some(0.0));
    let lean = landscape[0].style.lean.expect("the corners stay moved");
    assert_eq!((lean[0].y, lean[1].x, lean[3].x), (-8.0, 1.0, 8.0));
    assert_eq!(landscape[0].style.pad, Some(10.0));
    assert_eq!(landscape[1].style.opacity, Some(0.1));
    assert_eq!(landscape[1].style.text_scale, Some(3.0));
    assert_eq!(landscape[1].style.corner_size, Some(20.0));
    assert_eq!(landscape[1].style.pad, Some(0.0));

    let portrait = &opened.doc.layouts.portrait.tiles;
    assert_eq!(
        portrait[0].rect,
        Rect {
            x: 80.0,
            y: 150.0,
            w: 6.0,
            h: 5.0
        }
    );

    assert_close(opened.doc.scene.focal.x, 0.0, "focal x");
    assert_close(opened.doc.scene.focal.y, 1.0, "focal y");
    let hero = opened.doc.hero.as_ref().expect("the hero stays");
    assert_close(hero.anchor.x, 1.0, "anchor x");
    assert_close(hero.anchor.y, 0.0, "anchor y");

    let found = paths(&opened.notes);
    let expected = [
        "scene.focal",
        "hero.anchor",
        "layouts.landscape.tiles[0].rect",
        "layouts.landscape.tiles[0].style.opacity",
        "layouts.landscape.tiles[0].style.textScale",
        "layouts.landscape.tiles[0].style.cornerSize",
        "layouts.landscape.tiles[0].style.pad",
        "layouts.landscape.tiles[0].style.lean",
        "layouts.landscape.tiles[1].rect",
        "layouts.landscape.tiles[1].style.opacity",
        "layouts.landscape.tiles[1].style.textScale",
        "layouts.landscape.tiles[1].style.cornerSize",
        "layouts.landscape.tiles[1].style.pad",
        "layouts.portrait.tiles[0].rect",
    ];
    for path in expected {
        assert!(found.contains(&path), "missing note for {path}: {:#?}", opened.notes);
    }

    let again = validate(&opened.doc);
    assert!(
        again.notes.is_empty(),
        "a checked document is already clean: {:#?}",
        again.notes
    );
    assert_eq!(again.doc, opened.doc);
}

#[test]
fn unknown_widget_and_action_are_kept() {
    let value = json!({
        "layouts": { "landscape": { "tiles": [
            { "id": "future", "widget": "com.example.future", "rect": [2, 2, 20, 10],
              "actions": { "tap": { "name": "teleport.now" }, "hold": "app.open" } }
        ] } },
        "scene": { "reactions": [ { "when": "tap", "action": "sing.song" } ] }
    });
    let opened = open(value).expect("the document opens");
    let tile = &opened.doc.layouts.landscape.tiles[0];
    assert_eq!(tile.widget, "com.example.future");
    assert_eq!(tile.actions.tap.as_ref().expect("tap stays").name, "teleport.now");
    assert_eq!(tile.actions.hold.as_ref().expect("hold stays").name, "app.open");
    let reaction = &opened.doc.scene.reactions[0];
    assert_eq!(reaction.action.as_ref().expect("action stays").name, "sing.song");
    assert!(
        opened
            .notes
            .iter()
            .any(|note| note.path == "layouts.landscape.tiles[0].actions.tap"),
        "the unknown action is named: {:#?}",
        opened.notes
    );
    assert!(
        opened.notes.iter().any(|note| note.path == "scene.reactions[0].action"),
        "the unknown reaction action is named: {:#?}",
        opened.notes
    );
    assert!(
        opened.notes.iter().any(|note| note.message.contains("teleport.now")),
        "the note says which action is unknown"
    );
    assert!(
        !opened
            .notes
            .iter()
            .any(|note| note.path == "layouts.landscape.tiles[0].actions.hold"),
        "a known action is not noted"
    );
    assert!(opened.copy_on_edit, "a noted part keeps the original JSON");
}

#[test]
fn unknown_variant_and_effect_are_left_out_and_named() {
    let value = json!({
        "scene": { "effects": [ { "effect": "dust" }, { "effect": "lava" }, { "effect": "rain", "amount": 0.5 } ] },
        "layouts": { "landscape": { "tiles": [
            { "id": "a", "widget": "clock", "rect": [2, 2, 20, 10],
              "style": { "variant": "hologram", "corner": "hex", "pad": 2.0 } },
            { "id": "b", "widget": "clock", "rect": [24, 2, 20, 10] }
        ] } }
    });
    let opened = open(value).expect("the document opens");
    let tiles = &opened.doc.layouts.landscape.tiles;
    assert_eq!(tiles.len(), 2);
    assert_eq!(tiles[0].style.variant, Variant::Tile);
    assert_eq!(tiles[0].style.corner, None);
    assert_eq!(tiles[0].style.pad, Some(2.0));
    assert_eq!(tiles[1].style.variant, Variant::Tile);
    assert_eq!(opened.doc.scene.effects.len(), 2);
    assert_eq!(opened.doc.scene.effects[1].amount, 0.5);

    let found = paths(&opened.notes);
    for path in [
        "scene.effects[1].effect",
        "layouts.landscape.tiles[0].style.variant",
        "layouts.landscape.tiles[0].style.corner",
    ] {
        assert!(found.contains(&path), "missing note for {path}: {:#?}", opened.notes);
    }
    assert!(opened.copy_on_edit);
}

#[test]
fn newer_or_incomplete_is_never_written_over() {
    let golden = signal_lobby();
    let original = golden.clone();
    let opened = open(golden.clone()).expect("the reference lobby opens");
    assert!(
        opened.notes.is_empty(),
        "the reference lobby is clean: {:#?}",
        opened.notes
    );
    assert!(!opened.copy_on_edit);
    assert_eq!(golden, original, "reading does not change the original JSON");

    let mut newer = signal_lobby();
    newer["schema"] = json!(HomeDoc::SCHEMA + 3);
    let newer_before = newer.clone();
    let opened = open(newer.clone()).expect("a newer schema still opens");
    assert!(opened.copy_on_edit, "a newer schema is copied before the first edit");
    assert_eq!(opened.doc.schema, HomeDoc::SCHEMA + 3);
    assert_eq!(opened.doc.name, "Signal Lobby");
    assert_eq!(newer, newer_before, "the original JSON stays as it was");

    let mut incomplete = signal_lobby();
    incomplete["layouts"]["landscape"]["tiles"][3]
        .as_object_mut()
        .expect("a tile object")
        .remove("rect");
    let incomplete_before = incomplete.clone();
    let opened = open(incomplete.clone()).expect("the readable rest opens");
    assert!(
        opened.copy_on_edit,
        "a document with a part left out is copied before the first edit"
    );
    assert!(
        opened
            .notes
            .iter()
            .any(|note| note.path == "layouts.landscape.tiles[3]"),
        "the left-out tile is named: {:#?}",
        opened.notes
    );
    assert!(opened.doc.layouts.landscape.tiles.iter().all(|tile| tile.id != "news"));
    assert_eq!(incomplete, incomplete_before, "the original JSON stays as it was");

    let mut checked_away = signal_lobby();
    checked_away["hero"]["reactions"]
        .as_array_mut()
        .expect("reactions list")
        .push(json!({ "when": "open", "action": "home.preset" }));
    let opened = open(checked_away).expect("the rest opens");
    assert!(
        opened.copy_on_edit,
        "a part left out by checking also keeps the original JSON"
    );
    let hero = opened.doc.hero.as_ref().expect("hero");
    assert_eq!(hero.reactions.last().expect("last reaction").action, None);
    assert!(
        opened.notes.iter().any(|note| note.path == "hero.reactions[3].action"),
        "the left-out action is named: {:#?}",
        opened.notes
    );

    let empty = open(json!({})).expect("an empty document has all defaults");
    assert_eq!(empty.doc, HomeDoc::default());
    assert!(!empty.copy_on_edit);
    assert!(empty.notes.is_empty());
}

#[test]
fn reactions_are_checked() {
    let mut hero_reactions: Vec<Value> = (0..30).map(|_| json!({ "when": "tap" })).collect();
    hero_reactions[0]["spot"] = json!([0.9, -0.2, 0.4, 1.4]);
    hero_reactions[1]["say"] = json!("é".repeat(130));
    hero_reactions[2] = json!({ "when": "song", "action": "app.open" });
    hero_reactions[3] = json!({ "when": "hold", "action": "app.open" });
    hero_reactions[4] = json!({ "when": "hover", "action": "track.like" });
    hero_reactions[5]["say"] = json!("short");
    let scene_reactions: Vec<Value> = (0..25).map(|_| json!({ "when": "song", "gesture": "nod" })).collect();
    let value = json!({
        "scene": { "reactions": scene_reactions },
        "hero": { "art": { "kind": "builtin", "id": "muse-01" }, "reactions": hero_reactions }
    });

    let raw: HomeDoc = serde_json::from_value(value.clone()).expect("the raw document reads");
    let fixed = validate(&raw);
    let opened = open(value).expect("the document opens");
    assert_eq!(opened.doc, fixed.doc);
    assert_eq!(opened.notes, fixed.notes);
    assert!(opened.copy_on_edit);

    let doc = &fixed.doc;
    assert_eq!(doc.scene.reactions.len(), 24, "at most 24 reactions per picture");
    let hero = doc.hero.as_ref().expect("the hero stays");
    assert_eq!(hero.reactions.len(), 24);
    let spot = hero.reactions[0].spot.expect("the spot stays");
    assert_close(spot.x, 0.9, "spot x");
    assert_close(spot.y, 0.0, "spot y");
    assert_close(spot.w, 0.1, "spot w");
    assert_close(spot.h, 1.0, "spot h");
    let say = hero.reactions[1].say.as_deref().expect("the line stays");
    assert_eq!(say.chars().count(), 120);
    assert_eq!(say, "é".repeat(120));
    assert!(hero.reactions[2].action.is_none(), "an action does not run on song");
    assert!(hero.reactions[3].action.is_some(), "an action runs on hold");
    assert!(hero.reactions[4].action.is_none(), "an action does not run on hover");
    assert_eq!(hero.reactions[5].say.as_deref(), Some("short"));
    assert_eq!(doc.scene.reactions[0].gesture, Some(au_contracts::home::Gesture::Nod));

    let found = paths(&fixed.notes);
    for path in [
        "scene.reactions",
        "hero.reactions",
        "hero.reactions[0].spot",
        "hero.reactions[1].say",
        "hero.reactions[2].action",
        "hero.reactions[4].action",
    ] {
        assert!(found.contains(&path), "missing note for {path}: {:#?}", fixed.notes);
    }
    assert!(
        !found.contains(&"hero.reactions[3].action"),
        "an allowed action with a known name is not noted"
    );

    let again = validate(&fixed.doc);
    assert!(
        again.notes.is_empty(),
        "a checked document is already clean: {:#?}",
        again.notes
    );
    assert_eq!(again.doc, fixed.doc);
}

#[test]
fn unreadable_value_is_an_error() {
    let error = open(json!("not a lobby")).expect_err("text is not a lobby");
    assert_eq!(error.code, ErrorCode::InvalidInput);
}

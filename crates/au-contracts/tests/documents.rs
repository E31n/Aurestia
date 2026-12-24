//! Documents that people share: read what can be read, name the rest, write only what somebody chose.
#![cfg(test)]

use au_contracts::home::{Corner, HomeDoc, Skin, TileStyle, Variant};
use au_contracts::json::{MOST_PROBLEMS, read_tolerant};
use au_contracts::widget::{FieldKind, SettingField};
use serde_json::{Value, json};

fn signal_lobby() -> Value {
    serde_json::from_str(include_str!("../../../plan/contracts/golden/signal-lobby.json")).unwrap()
}

#[test]
fn signal_lobby_parses() {
    let (doc, problems) = read_tolerant::<HomeDoc>(signal_lobby());
    assert_eq!(problems, []);
    let doc = doc.unwrap();
    assert_eq!(doc.name, "Signal Lobby");
    assert!(doc.layouts.landscape.tiles.len() > 10 && doc.layouts.portrait.tiles.len() > 5);
    assert_eq!(doc.motion.idle, 1.0, "left out in the file, so it is the default");

    let written = serde_json::to_value(&doc).unwrap();
    assert_eq!(serde_json::from_value::<HomeDoc>(written.clone()).unwrap(), doc);
    assert_eq!(
        written["scene"].get("scale"),
        None,
        "1 is the default, so it is left out"
    );
    assert_eq!(
        written["motion"],
        json!({ "beat": doc.motion.beat }),
        "only this one differs"
    );
    assert_eq!(serde_json::to_value(HomeDoc::default()).unwrap(), json!({}));
}

#[test]
fn unknown_parts_are_left_out() {
    let mut lobby = signal_lobby();
    let tiles = lobby["layouts"]["landscape"]["tiles"].as_array_mut().unwrap();
    let count = tiles.len();
    tiles[1]["style"] = json!({ "variant": "hologram", "corner": "cut" });
    tiles[2]["widget"] = json!("com.example.unknown");
    tiles[2]["actions"] = json!({ "tap": { "name": "teleport.now" } });
    tiles[3].as_object_mut().unwrap().remove("rect");
    let missing = tiles[3]["id"].clone();
    lobby["scene"]["effects"] =
        json!([{ "effect": "dust" }, { "effect": "lava" }, { "effect": "rain", "amount": 0.5 }]);
    lobby["name"] = json!(42);

    let (doc, problems) = read_tolerant::<HomeDoc>(lobby);
    let doc = doc.unwrap();
    let tiles = &doc.layouts.landscape.tiles;
    assert_eq!(tiles.len(), count - 1);
    assert!(
        tiles.iter().all(|tile| tile.id != missing),
        "only the tile without a place is gone"
    );
    let style = TileStyle {
        corner: Some(Corner::Cut),
        ..TileStyle::default()
    };
    assert_eq!(
        tiles[1].style, style,
        "the variant falls back to its default, the corner stays"
    );
    assert_eq!(tiles[2].widget, "com.example.unknown");
    assert_eq!(tiles[2].actions.tap.as_ref().unwrap().name, "teleport.now");
    assert_eq!(doc.scene.effects.len(), 2);
    assert_eq!(doc.name, "");

    let mut paths: Vec<&str> = problems.iter().map(|problem| problem.path.as_str()).collect();
    paths.sort_unstable();
    let expected = [
        "layouts.landscape.tiles[1].style.variant",
        "layouts.landscape.tiles[3]",
        "name",
        "scene.effects[1].effect",
    ];
    assert_eq!(paths, expected, "each mistake once: {problems:#?}");
}

#[test]
fn nothing_usable_is_nothing() {
    let (doc, problems) = read_tolerant::<HomeDoc>(json!("a text"));
    assert_eq!((doc, problems.len()), (None, 1));
}

#[test]
fn nothing_but_mistakes_is_given_up() {
    let mut lobby = signal_lobby();
    lobby["layouts"]["landscape"]["tiles"] = Value::Array(vec![json!({ "rect": "here" }); 20_000]);
    let (doc, problems) = read_tolerant::<HomeDoc>(lobby);
    assert_eq!((doc, problems.len()), (None, MOST_PROBLEMS));
}

#[test]
fn one_broken_look_does_not_break_a_skin() {
    let look = json!({ "fill": "surface", "ink": "ink", "inkMuted": "inkMuted" });
    let (skin, problems) = read_tolerant::<Skin>(json!({
        "id": "a", "name": "A",
        "looks": { "tile": look, "hero": 5, "hologram": look, "banner": { "fill": "accent", "ink": "ink" } },
        "ornaments": { "tile": [], "hologram": [] },
        "emblems": { "clock": { "layers": [{ "path": "M0 0" }, { "color": "ink" }] } },
    }));
    let skin = skin.unwrap();
    assert_eq!(skin.looks.keys().collect::<Vec<_>>(), [&Variant::Tile]);
    assert_eq!(skin.emblems["clock"].layers.len(), 1);
    let mut paths: Vec<&str> = problems.iter().map(|problem| problem.path.as_str()).collect();
    paths.sort_unstable();
    let expected = [
        "emblems.clock.layers[1]",
        "looks.banner",
        "looks.hero",
        "looks.hologram",
        "ornaments.hologram",
    ];
    assert_eq!(paths, expected);
}

#[test]
fn a_manifest_may_leave_out_what_is_usual() {
    let field: SettingField =
        serde_json::from_value(json!({ "key": "rows", "kind": "number", "label": "Songs", "max": 10 })).unwrap();
    assert_eq!(
        field.kind,
        FieldKind::Number {
            min: 0.0,
            max: 10.0,
            step: 1.0
        }
    );
    assert_eq!(field.default, Value::Null);
}

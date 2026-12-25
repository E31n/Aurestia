//! Block widgets: the contract examples, filters, conditions, repetition, versions, problems and limits.
#![cfg(test)]
#![recursion_limit = "256"]

use std::collections::BTreeSet;

use au_contracts::home::Size;
use au_contracts::widget::Block;
use au_widgets::blocks::{Clock, Values, check, evaluate, press_action, uses};
use au_widgets::frame::{Limits, finish};
use serde_json::{Value, json};

fn size() -> Size {
    Size { w: 28.0, h: 22.0 }
}

fn eval_tree(manifest: &Value, values: &Values) -> Value {
    let (tree, problems) = evaluate(manifest, values, size());
    assert!(problems.is_empty(), "unexpected problems: {problems:#?}");
    tree
}

fn children_of(node: &Value) -> &[Value] {
    node.get("children")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn text_of(node: &Value) -> &str {
    node.get("value")
        .and_then(|value| value.get("value"))
        .and_then(Value::as_str)
        .expect("a fixed text value")
}

fn collect_texts(node: &Value, out: &mut Vec<String>) {
    if node.get("kind").and_then(Value::as_str) == Some("text") {
        out.push(text_of(node).to_string());
    }
    for child in children_of(node) {
        collect_texts(child, out);
    }
}

fn flat_texts(node: &Value) -> Vec<String> {
    let mut out = Vec::new();
    collect_texts(node, &mut out);
    out
}

fn texts_manifest(templates: &[&str]) -> Value {
    let children: Vec<Value> = templates
        .iter()
        .map(|template| json!({"kind": "text", "value": template}))
        .collect();
    json!({"view": {"kind": "column", "children": children}})
}

fn eval_templates(values: &Values, templates: &[&str]) -> Vec<String> {
    let tree = eval_tree(&texts_manifest(templates), values);
    flat_texts(&tree)
}

fn example_manifest() -> Value {
    json!({
        "schema": 1, "id": "dev.example.playlist-peek", "name": "Playlist peek", "version": "1.0.0",
        "author": "Example", "license": "MIT",
        "size": { "min": [14, 10], "default": [28, 22], "max": [80, 60] },
        "uses": ["library", "playing", "do:queue"],
        "settings": [
            { "key": "playlist", "kind": "playlist", "label": "Playlist" },
            { "key": "rows", "kind": "number", "label": "Songs", "default": 4, "min": 1, "max": 10 }
        ],
        "data": { "songs": { "from": "tracks", "playlist": "{config.playlist}", "sort": "added", "limit": "{config.rows}" } },
        "view": { "kind": "column", "gap": 1, "pad": 2, "children": [
            { "kind": "text", "value": "{config.playlist.name|upper}", "role": "label" },
            { "kind": "each", "in": "{songs}", "show":
                { "kind": "row", "gap": 1, "press": { "name": "queue.play", "args": { "playlist": "{config.playlist}", "start": "{index}" } }, "children": [
                    { "kind": "cover", "of": "{item.cover}", "size": 4 },
                    { "kind": "text", "value": "{item.title}", "role": "body", "lines": 1, "grow": 1 },
                    { "kind": "icon", "name": "audio-lines", "if": "item.track == playing.track" } ] },
                "empty": { "kind": "text", "value": "Pick a playlist in this tile's settings", "role": "body" } } ] }
    })
}

fn example_values() -> Values {
    Values::new(json!({
        "config": {
            "playlist": { "id": 3, "name": "Morning Mix" },
            "rows": 4
        },
        "playing": { "track": 11, "artist": "Nova Kei" },
        "songs": [
            { "id": 1, "title": "First Light", "cover": 101, "track": 10 },
            { "id": 2, "title": "Second Wind", "cover": 102, "track": 11 },
            { "id": 3, "title": "Third Rail", "cover": 103, "track": 12 },
            { "id": 4, "title": "Fourth Wall", "cover": 104, "track": 13 }
        ]
    }))
}

#[test]
fn examples_of_the_contract() {
    let manifest = example_manifest();
    let problems = check(&manifest);
    assert!(problems.is_empty(), "the example is clean: {problems:#?}");

    let found = uses(&manifest);
    let expected: BTreeSet<String> = ["playing", "songs"].into_iter().map(String::from).collect();
    assert_eq!(found, expected, "uses names the game data and the list");

    let tree = eval_tree(&manifest, &example_values());
    assert_eq!(tree.get("kind").and_then(Value::as_str), Some("column"));
    let children = children_of(&tree);
    assert_eq!(children.len(), 5, "one label and four rows, flattened out of each");
    assert_eq!(text_of(&children[0]), "MORNING MIX");

    let mut icons = 0;
    for (row_index, row) in children[1..].iter().enumerate() {
        assert_eq!(row.get("kind").and_then(Value::as_str), Some("row"));
        let row_children = children_of(row);
        assert_eq!(
            text_of(&row_children[1]),
            ["First Light", "Second Wind", "Third Rail", "Fourth Wall"][row_index]
        );
        assert_eq!(
            row_children[0].get("of").and_then(Value::as_i64),
            Some(101 + row_index as i64)
        );
        let press = row
            .get("press")
            .and_then(Value::as_str)
            .expect("the row carries its action");
        let action = press_action(press).expect("the action reads back");
        assert_eq!(action.name, "queue.play");
        assert_eq!(
            action.args.get("playlist"),
            Some(&json!({"id": 3, "name": "Morning Mix"}))
        );
        assert_eq!(action.args.get("start"), Some(&json!(row_index)));
        if row_children.len() == 3 {
            icons += 1;
            assert_eq!(row_children[2].get("name").and_then(Value::as_str), Some("audio-lines"));
        }
    }
    assert_eq!(icons, 1, "the if on the icon keeps only the playing track");

    let values = Values::new(json!({
        "playing": { "artist": "Nova Kei", "left": 161 },
        "queue": { "left": 12 },
        "library": { "tracks": 3240 }
    }));
    let rows = eval_templates(
        &values,
        &[
            "{playing.artist} · {playing.album|or:Single}",
            "{playing.left|time} left",
            "{queue.left} {queue.left|plural:song,songs}",
            "{library.tracks|number}",
        ],
    );
    assert_eq!(rows, vec!["Nova Kei · Single", "2:41 left", "12 songs", "3 240"]);
}

#[test]
fn types_are_kept() {
    let manifest = json!({"view": {"kind": "column", "children": [
        { "kind": "bar", "value": "{progress}" },
        { "kind": "text", "value": "{count}" },
        { "kind": "cover", "of": "{cover}", "size": 4 },
        { "kind": "each", "in": "{songs}", "show": { "kind": "text", "value": "{item.name}" } },
        { "kind": "chart", "values": "{days}" },
        { "kind": "text", "value": "one line", "lines": 3, "scale": 1.5 },
        { "kind": "stars", "value": "{rating}", "track": "{track}" },
        { "kind": "bar", "value": "{live.progress}" },
        { "kind": "text", "value": "{live.clock}" }
    ]}});
    let problems = check(&manifest);
    assert!(problems.is_empty(), "{problems:#?}");
    let values = Values::new(json!({
        "progress": 0.5,
        "count": 12,
        "cover": 42,
        "songs": [{"name": "A"}, {"name": "B"}],
        "days": [0.1, 0.5, 1.0],
        "rating": 4,
        "track": 7
    }));
    let tree = eval_tree(&manifest, &values);
    let children = children_of(&tree);
    assert_eq!(children.len(), 10, "the each expands in place");

    let bar = &children[0];
    let value = bar.get("value").expect("a bar has a value");
    assert_eq!(value.get("kind").and_then(Value::as_str), Some("fixed"));
    assert_eq!(value.get("value").and_then(Value::as_f64), Some(0.5));

    assert_eq!(text_of(&children[1]), "12");
    assert_eq!(children[2].get("of").and_then(Value::as_i64), Some(42));
    assert_eq!(text_of(&children[3]), "A");
    assert_eq!(text_of(&children[4]), "B");
    let days = children[5]
        .get("values")
        .and_then(Value::as_array)
        .expect("chart values stay a list");
    assert_eq!(days.len(), 3);
    assert_eq!(days[1].as_f64(), Some(0.5));
    assert_eq!(children[6].get("lines").and_then(Value::as_u64), Some(3));
    assert_eq!(children[6].get("scale").and_then(Value::as_f64), Some(1.5));
    assert_eq!(children[7].get("value").and_then(Value::as_u64), Some(4));
    assert_eq!(children[7].get("track").and_then(Value::as_i64), Some(7));
    let live_bar = children[8].get("value").expect("live bar value");
    assert_eq!(live_bar.get("kind").and_then(Value::as_str), Some("live"));
    assert_eq!(live_bar.get("value").and_then(Value::as_str), Some("progress"));
    let live_text = children[9].get("value").expect("live text value");
    assert_eq!(live_text.get("kind").and_then(Value::as_str), Some("live"));
    assert_eq!(live_text.get("value").and_then(Value::as_str), Some("clock"));
}

#[test]
fn missing_values_never_fail() {
    let manifest = json!({"view": {"kind": "column", "children": [
        { "kind": "text", "value": "{no.thing}" },
        { "kind": "text", "value": "{no.thing|time}" },
        { "kind": "text", "value": "{no.thing|plural:song,songs}" },
        { "kind": "text", "value": "{no.thing|or:Fallback}" },
        { "kind": "bar", "value": "{no.progress}" },
        { "kind": "ring", "value": "{no.progress}" },
        { "kind": "cover", "of": "{no.cover}", "size": 4 },
        { "kind": "stars", "value": "{no.rating}" },
        { "kind": "button", "text": "{no.label}" },
        { "kind": "picture", "art": "{no.art}" },
        { "kind": "chart", "values": "{no.days}" },
        { "kind": "each", "in": "{no.list}", "show": { "kind": "text", "value": "never" },
            "empty": { "kind": "text", "value": "Nothing" } }
    ]}});
    let values = Values::empty();
    assert!(check(&manifest).is_empty());
    let tree = eval_tree(&manifest, &values);
    let children = children_of(&tree);

    assert_eq!(text_of(&children[0]), "");
    assert_eq!(text_of(&children[1]), "");
    assert_eq!(text_of(&children[2]), "");
    assert_eq!(text_of(&children[3]), "Fallback");
    let bar_value = children[4].get("value").expect("bar value");
    assert_eq!(bar_value.get("value").and_then(Value::as_f64), Some(0.0));
    let ring_value = children[5].get("value").expect("ring value");
    assert_eq!(ring_value.get("value").and_then(Value::as_f64), Some(0.0));
    assert!(children[6].get("of").is_some_and(Value::is_null));
    assert_eq!(children[7].get("value").and_then(Value::as_u64), Some(0));
    assert!(children[8].get("text").is_some_and(Value::is_null));
    let art = children[9].get("art").expect("picture art");
    assert_eq!(art.get("kind").and_then(Value::as_str), Some("loading"));
    assert_eq!(
        children[10].get("values").and_then(Value::as_array).map(Vec::len),
        Some(0)
    );
    assert_eq!(text_of(&children[11]), "Nothing");
    assert_eq!(flat_texts(&tree), vec!["", "", "", "Fallback", "Nothing"]);
}

#[test]
fn every_filter() {
    let now = 1_700_000_000_000_i64;
    let values = Values::new(json!({
        "secs": 161,
        "long_secs": 3723,
        "zero": 0,
        "neg": -5,
        "text": "abc",
        "mins": 150,
        "mins2": 45,
        "mins3": 120,
        "n": 3240,
        "big_n": 1_234_567,
        "negfloat": -1234.5,
        "negzero": -0.0,
        "huge_n": 1e300,
        "huge_p": 1e308,
        "ratio": 0.42,
        "one_ratio": 1.0,
        "tiny_ratio": -0.004,
        "at": 52_320_000,
        "clock_text": "early",
        "epoch": 0,
        "day": 86_400_000,
        "before": -86_400_000,
        "ago3": 1_699_999_820_000_i64,
        "ago1": 1_699_999_940_000_i64,
        "ago30": 1_699_999_970_000_i64,
        "future": 1_700_007_200_000_i64,
        "just": 1_699_999_999_500_i64,
        "ago_text": "yesterday",
        "name": "Nova Kei",
        "num": 3.6,
        "neg_half": -2.5,
        "neg_tiny": -0.1,
        "numstr": "3.2",
        "album": "Album",
        "zero_count": 0,
        "one": 1,
        "many": 12,
        "negone": -1,
        "empty": "",
        "arr": [1, 2]
    }))
    .with_clock(Clock {
        now_ms: now,
        utc_offset_min: 0,
    });

    let cases: Vec<(&str, &str)> = vec![
        ("{secs|time}", "2:41"),
        ("{long_secs|time}", "1:02:03"),
        ("{zero|time}", "0:00"),
        ("{neg|time}", "-0:05"),
        ("{text|time}", "abc"),
        ("{missing|time}", ""),
        ("{mins|hours}", "2 h 30 min"),
        ("{mins2|hours}", "45 min"),
        ("{mins3|hours}", "2 h"),
        ("{text|hours}", "abc"),
        ("{n|number}", "3 240"),
        ("{big_n|number}", "1 234 567"),
        ("{negfloat|number}", "-1 234.5"),
        ("{negzero|number}", "0"),
        ("{text|number}", "abc"),
        ("{missing|number}", ""),
        ("{ratio|percent}", "42%"),
        ("{one_ratio|percent}", "100%"),
        ("{tiny_ratio|percent}", "0%"),
        ("{text|percent}", "abc"),
        ("{at|clock}", "14:32"),
        ("{clock_text|clock}", "early"),
        ("{epoch|date}", "1970-01-01"),
        ("{day|date}", "1970-01-02"),
        ("{before|date}", "1969-12-31"),
        ("{text|date}", "abc"),
        ("{ago3|ago}", "3 minutes ago"),
        ("{ago1|ago}", "1 minute ago"),
        ("{ago30|ago}", "30 seconds ago"),
        ("{future|ago}", "in 2 hours"),
        ("{just|ago}", "just now"),
        ("{ago_text|ago}", "yesterday"),
        ("{name|upper}", "NOVA KEI"),
        ("{missing|upper}", ""),
        ("{arr|upper}", ""),
        ("{num|round}", "4"),
        ("{neg_half|round}", "-3"),
        ("{neg_tiny|round}", "0"),
        ("{numstr|round}", "3"),
        ("{text|round}", "abc"),
        ("{missing|or:Single}", "Single"),
        ("{empty|or:Single}", "Single"),
        ("{album|or:Single}", "Album"),
        ("{zero_count|or:Single}", "0"),
        ("{missing|plural:song,songs}", ""),
        ("{one|plural:song,songs}", "song"),
        ("{many|plural:song,songs}", "songs"),
        ("{negone|plural:song,songs}", "song"),
        ("{zero|plural:song,songs}", "songs"),
        ("{text|plural:song,songs}", "abc"),
        ("{n|number|upper}", "3 240"),
        ("{missing|or:Single|upper}", "SINGLE"),
        ("{many|plural:song,songs|upper}", "SONGS"),
    ];
    let templates: Vec<&str> = cases.iter().map(|(template, _)| *template).collect();
    let texts = eval_templates(&values, &templates);
    for (case, actual) in cases.iter().zip(&texts) {
        let (template, expected) = *case;
        assert_eq!(actual.as_str(), expected, "for {template}");
    }

    let huge = eval_templates(&values, &["{huge_n|number}", "{huge_p|percent}"]);
    assert!(huge[0].starts_with("1 "), "grouped huge number: {:.20}", huge[0]);
    assert!(huge[0].chars().all(|c| c.is_ascii_digit() || c == ' '));
    assert!(huge[0].len() > 300);
    for text in &huge {
        assert!(!text.contains("NaN") && !text.contains("inf"), "no infinity: {text}");
    }
}

fn shown(condition: &str, values: &Values) -> bool {
    let manifest = json!({"view": {"kind": "column", "children": [
        { "kind": "text", "value": "shown", "if": condition }
    ]}});
    let tree = eval_tree(&manifest, values);
    children_of(&tree).len() == 1
}

#[test]
fn clock_and_date_are_those_on_the_wall() {
    let manifest = json!({"view": { "kind": "text", "value": "{at|date} {at|clock}, {at|ago}, {at|day}" }});
    let at = 1_767_212_100_000_i64;
    let shown = |utc_offset_min| {
        let now_ms = at + 120_000;
        let values = Values::new(json!({ "at": at })).with_clock(Clock { now_ms, utc_offset_min });
        text_of(&eval_tree(&manifest, &values)).to_owned()
    };
    assert_eq!(shown(0), "2025-12-31 20:15, 2 minutes ago, Wednesday, 31 December");
    assert_eq!(shown(330), "2026-01-01 01:45, 2 minutes ago, Thursday, 1 January");
    assert_eq!(shown(-480), "2025-12-31 12:15, 2 minutes ago, Wednesday, 31 December");
}

#[test]
fn conditions() {
    let values = Values::new(json!({
        "playing": { "active": true, "track": 7, "liked": false, "rating": 4, "source": "local" },
        "target": { "track": 7 },
        "queue": { "left": 12 },
        "lyrics": { "line": "A line" },
        "empty_text": "",
        "flag_false": false,
        "nullable": null
    }));
    let quiet = Values::new(json!({
        "playing": { "active": true },
        "empty_text": "",
        "nullable": null
    }));
    let true_cases = [
        "playing.active",
        "playing.track == target.track",
        "missing.track == missing_other.track",
        "missing.track != playing.track",
        "missing.track != 'local'",
        "empty_text == ''",
        "playing.source == 'local'",
        "playing.source >= 'local'",
        "playing.active == true",
        "playing.active != false",
        "playing.liked == false",
        "missing.flag != false",
        "playing.rating >= 4",
        "queue.left > 0",
        "queue.left >= 12",
        "queue.left <= 12",
        "queue.left == 12",
        "!missing.flag",
        "nullable == missing",
        "playing.source > missing.text",
        "missing.text < playing.source",
    ];
    for condition in true_cases {
        assert!(shown(condition, &values), "{condition} should be true");
    }
    let false_cases = [
        "flag_false",
        "!lyrics.line",
        "!playing.active",
        "playing.track != target.track",
        "playing.track == missing.track",
        "missing.track != missing_other.track",
        "missing.track == 'local'",
        "empty_text == 'x'",
        "playing.source == 'remote'",
        "playing.active == false",
        "playing.liked == true",
        "missing.flag == false",
        "playing.rating > 4",
        "queue.left > 12",
        "queue.left < 12",
        "queue.left != 12",
        "queue.left == '12'",
        "playing.source < missing.text",
        "missing.text > playing.source",
    ];
    for condition in false_cases {
        assert!(!shown(condition, &values), "{condition} should be false");
    }
    assert!(
        shown("!lyrics.line", &quiet),
        "a missing line is false, so ! it is true"
    );
    assert!(!shown("queue.left > 0", &quiet));
    assert!(shown("nullable == missing", &quiet));
}

#[test]
fn each_with_item_index_and_empty() {
    let manifest = json!({"view": {"kind": "column", "children": [
        { "kind": "each", "in": "{groups}", "show": { "kind": "column", "children": [
            { "kind": "text", "value": "{index}" },
            { "kind": "text", "value": "{item.name}" },
            { "kind": "each", "in": "{item.members}", "show": { "kind": "row", "children": [
                { "kind": "text", "value": "{item.name}" },
                { "kind": "text", "value": "{index}" }
            ] }, "empty": { "kind": "text", "value": "empty {item.name}" } }
        ] } },
        { "kind": "each", "in": "{none}", "show": { "kind": "text", "value": "never" },
            "empty": { "kind": "text", "value": "Nothing" } },
        { "kind": "each", "in": "{many}", "max": 2, "show": { "kind": "text", "value": "{item}" } }
    ]}});
    let values = Values::new(json!({
        "groups": [
            { "name": "A", "members": [{ "name": "a0" }, { "name": "a1" }] },
            { "name": "B", "members": [] }
        ],
        "many": ["x", "y", "z"]
    }));
    let tree = eval_tree(&manifest, &values);
    let top = children_of(&tree);
    assert_eq!(
        top.len(),
        5,
        "two group columns, the empty list, and two of three limited"
    );

    assert_eq!(top[0].get("kind").and_then(Value::as_str), Some("column"));
    let first = children_of(&top[0]);
    assert_eq!(first.len(), 4);
    assert_eq!(text_of(&first[0]), "0");
    assert_eq!(text_of(&first[1]), "A");
    assert_eq!(first[2].get("kind").and_then(Value::as_str), Some("row"));
    assert_eq!(flat_texts(&first[2]), vec!["a0", "0"]);
    assert_eq!(flat_texts(&first[3]), vec!["a1", "1"]);

    assert_eq!(top[1].get("kind").and_then(Value::as_str), Some("column"));
    assert_eq!(flat_texts(&top[1]), vec!["1", "B", "empty B"]);
    assert_eq!(text_of(&top[2]), "Nothing");
    assert_eq!(text_of(&top[3]), "x");
    assert_eq!(text_of(&top[4]), "y");
}

#[test]
fn numbers_and_colours_from_the_data() {
    let manifest = json!({"view": {"kind": "stack", "children": [
        {"kind": "each", "in": "{songs}", "show": {
            "kind": "cover", "of": "{item.cover}", "size": 8, "lift": 2, "dy": -1.5, "fill": "cover",
            "h": "{item.duration|scale:100,300,10,20}", "turn": "{index|scale:0,2,-14,14}", "opacity": "{item.none}"
        }},
        {"kind": "text", "value": "now", "color": "coverInk"}
    ]}});
    assert!(check(&manifest).is_empty(), "{:?}", check(&manifest));
    let values = Values::new(json!({"playing": {"cover": 9}, "songs": [
        {"cover": 4, "duration": 200}, {"cover": 5, "duration": 900}, {"duration": "soon"}
    ]}));
    let (frame, problems) = finish(eval_tree(&manifest, &values), &Limits::default());
    assert!(problems.is_empty(), "{problems:?}");
    let Block::Stack { children } = &frame.root.block else {
        panic!("a stack")
    };
    let of = |i: usize| &children[i].common;
    assert_eq!(
        (of(0).h, of(0).turn, of(0).lift, of(0).dy),
        (Some(15.0), -14.0, 2.0, -1.5)
    );
    assert_eq!((of(1).h, of(1).turn, of(1).opacity), (Some(20.0), 0.0, 1.0));
    assert_eq!((of(2).h, of(2).turn), (None, 14.0));
    let fill = |i: usize| of(i).fill.clone().map(String::from);
    assert_eq!(fill(0).as_deref(), Some("cover:4"));
    assert_eq!(
        fill(2).as_deref(),
        Some("cover:9"),
        "an entry without a cover: the song that plays"
    );
    let Block::Text { color, .. } = &children[3].block else {
        panic!("a text")
    };
    assert_eq!(String::from(color.clone()), "coverInk:9");

    let wrong = json!({"view": {"kind": "text", "value": "a", "turn": 5, "h": "{index|scale:1,1,2,3}"}});
    assert_eq!(check(&wrong).len(), 2, "{:?}", check(&wrong));
}

#[test]
fn versions_by_size() {
    let manifest = json!({"views": [
        { "from": [40, 20], "view": { "kind": "text", "value": "big" } },
        { "from": [20, 10], "view": { "kind": "text", "value": "medium" } },
        { "view": { "kind": "text", "value": "small" } }
    ]});
    let values = Values::empty();
    let pick = |w: f32, h: f32| -> String {
        let (tree, problems) = evaluate(&manifest, &values, Size { w, h });
        assert!(problems.is_empty(), "{problems:#?}");
        text_of(&tree).to_string()
    };
    assert_eq!(pick(50.0, 30.0), "big");
    assert_eq!(pick(40.0, 20.0), "big");
    assert_eq!(pick(39.9, 30.0), "medium");
    assert_eq!(pick(20.0, 10.0), "medium");
    assert_eq!(pick(19.0, 10.0), "small");
    assert_eq!(pick(100.0, 5.0), "small");

    let sized = json!({"view": {"kind": "text", "value": "{size.w} by {size.h}"}});
    let (tree, problems) = evaluate(&sized, &Values::empty(), Size { w: 28.0, h: 22.0 });
    assert!(problems.is_empty());
    assert_eq!(text_of(&tree), "28 by 22");
    assert!(uses(&sized).is_empty(), "size is passed on its own, not a topic");
}

#[test]
fn problems_name_the_place() {
    let cases: Vec<(Value, &str, &str)> = vec![
        (json!({"view": {"kind": "sparkle"}}), "view.kind", "unknown block"),
        (
            json!({"view": {"kind": "column", "children": [{"value": "x"}]}}),
            "view.children[0].kind",
            "needs a kind",
        ),
        (
            json!({"view": {"kind": "column", "children": 4}}),
            "view.children",
            "list",
        ),
        (
            json!({"view": {"kind": "text", "value": "{playing.title"}}),
            "view.value",
            "missing",
        ),
        (
            json!({"view": {"kind": "text", "value": "{playing.title|shouty}"}}),
            "view.value",
            "unknown filter",
        ),
        (
            json!({"view": {"kind": "text", "value": "{queue.left|plural:song}"}}),
            "view.value",
            "plural",
        ),
        (
            json!({"view": {"kind": "text", "value": "{playing..title}"}}),
            "view.value",
            "empty part",
        ),
        (
            json!({"view": {"kind": "text", "if": "queue.left >"}}),
            "view.if",
            "not complete",
        ),
        (json!({"view": {"kind": "text", "if": 12}}), "view.if", "condition"),
        (
            json!({"view": {"kind": "text", "press": "playback.teleport"}}),
            "view.press",
            "unknown action",
        ),
        (
            json!({"view": {"kind": "text", "press": {"name": "playback.toggle", "args": 3}}}),
            "view.press.args",
            "object",
        ),
        (
            json!({"view": {"kind": "text", "press": {"name": "queue.play", "args": {"playlist": "{config.playlist"}}}}),
            "view.press.args.playlist",
            "missing",
        ),
        (
            json!({"view": {"kind": "text", "align": "middle"}}),
            "view.align",
            "one of",
        ),
        (
            json!({"view": {"kind": "text", "color": "#12345"}}),
            "view.color",
            "colour",
        ),
        (
            json!({"view": {"kind": "text", "opacity": 1.5}}),
            "view.opacity",
            "from 0 to 1",
        ),
        (
            json!({"view": {"kind": "space", "shadow": 2}}),
            "view.shadow",
            "unknown field",
        ),
        (
            json!({"view": {"kind": "each", "show": {"kind": "space"}}}),
            "view.in",
            "each needs",
        ),
        (json!({"view": {"kind": "each", "in": "{songs}"}}), "view.show", "show"),
        (
            json!({"view": {"kind": "each", "in": "{songs}", "max": 100, "show": {"kind": "space"}}}),
            "view.max",
            "1 to 50",
        ),
        (json!({"view": {"kind": "lyric", "lines": 9}}), "view.lines", "1 to 5"),
        (json!({"view": {"kind": "bar", "value": 2}}), "view.value", "0 to 1"),
        (
            json!({"view": {"kind": "slider", "of": "teleport"}}),
            "view.of",
            "unknown control",
        ),
        (
            json!({"view": {"kind": "toggle", "of": "volume"}}),
            "view.of",
            "unknown control",
        ),
        (
            json!({"view": {"kind": "picture", "fit": "stretch"}}),
            "view.fit",
            "one of",
        ),
        (json!({"views": 3}), "views", "list"),
        (json!({"views": [{"from": [40, 20]}]}), "views[0].view", "needs"),
        (
            json!({"views": [{"from": [40], "view": {"kind": "space"}}]}),
            "views[0].from",
            "from",
        ),
        (json!({"data": []}), "data", "object"),
        (json!({"data": {"songs": {}}}), "data.songs.from", "source"),
        (
            json!({"data": {"songs": {"from": "tracks", "limit": 51}}}),
            "data.songs.limit",
            "1 to 50",
        ),
    ];
    assert_eq!(cases.len(), 30);
    for (index, (manifest, path, word)) in cases.iter().enumerate() {
        let problems = check(manifest);
        let lower = word.to_lowercase();
        assert!(
            problems.iter().any(
                |problem| problem.path.as_str() == *path && problem.message.to_lowercase().contains(lower.as_str())
            ),
            "case {index} expected {path} with {word:?}, got {problems:#?}"
        );
    }
    let both = check(&json!({"view": {"kind": "bar", "value": 2, "color": "#zzz"}}));
    let paths: Vec<&str> = both.iter().map(|problem| problem.path.as_str()).collect();
    assert!(paths.contains(&"view.value"));
    assert!(paths.contains(&"view.color"));
}

fn count_nodes(node: &Value) -> usize {
    1 + children_of(node).iter().map(count_nodes).sum::<usize>()
}

fn depth_of(node: &Value) -> usize {
    1 + children_of(node).iter().map(depth_of).max().unwrap_or(0)
}

fn frame_node_count(node: &au_contracts::widget::Node) -> usize {
    1 + match &node.block {
        Block::Column { children, .. } | Block::Row { children, .. } => children.iter().map(frame_node_count).sum(),
        Block::Stack { children }
        | Block::Scroll { children }
        | Block::Carousel { children, .. }
        | Block::Grid { children, .. }
        | Block::Ring { children, .. } => children.iter().map(frame_node_count).sum(),
        _ => 0,
    }
}

fn frame_depth(node: &au_contracts::widget::Node) -> usize {
    1 + match &node.block {
        Block::Column { children, .. } | Block::Row { children, .. } => {
            children.iter().map(frame_depth).max().unwrap_or(0)
        }
        Block::Stack { children }
        | Block::Scroll { children }
        | Block::Carousel { children, .. }
        | Block::Grid { children, .. }
        | Block::Ring { children, .. } => children.iter().map(frame_depth).max().unwrap_or(0),
        _ => 0,
    }
}

#[test]
fn limits_cut_instead_of_failing() {
    let text_child = |index: usize| json!({"kind": "text", "value": format!("item {index}")});

    let wide: Vec<Value> = (0..400usize).map(text_child).collect();
    let manifest = json!({"view": {"kind": "column", "children": wide}});
    let (tree, problems) = evaluate(&manifest, &Values::empty(), size());
    assert!(
        problems.iter().any(|problem| problem.message.contains("300")),
        "the block cut is named: {problems:#?}"
    );
    assert!(count_nodes(&tree) <= 300);
    assert!(problems.len() <= 100);

    let mut deep = json!({"kind": "text", "value": "leaf"});
    for _ in 0..20 {
        deep = json!({"kind": "column", "children": [deep]});
    }
    let (tree, problems) = evaluate(&json!({"view": deep}), &Values::empty(), size());
    assert!(problems.iter().any(|problem| problem.message.contains("12")));
    assert!(depth_of(&tree) <= 12);

    let long = "é".repeat(600);
    let text_manifest = json!({"view": {"kind": "text", "value": long, "label": long}});
    let values = Values::empty();
    let tree = eval_tree(&text_manifest, &values);
    let stored = text_of(&tree);
    assert_eq!(stored.chars().count(), 500);
    assert!(stored.chars().all(|c| c == 'é'));
    assert_eq!(
        tree.get("label")
            .and_then(Value::as_str)
            .map(|label| label.chars().count()),
        Some(500)
    );

    let many: Vec<Value> = (0..400u64).map(Value::from).collect();
    let list_values = Values::new(json!({"items": many}));
    let list_manifest = json!({"view": {"kind": "each", "in": "{items}", "show": {"kind": "text", "value": "{item}"}}});
    let (tree, problems) = evaluate(&list_manifest, &list_values, size());
    assert!(
        problems.iter().any(|problem| problem.message.contains("200")),
        "the list cut is named: {problems:#?}"
    );
    assert!(count_nodes(&tree) <= 201);

    let mut nested = json!({"kind": "text", "value": "leaf"});
    for _ in 0..15 {
        nested = json!({"kind": "each", "in": "{list}", "show": nested});
    }
    let nested_values = Values::new(json!({"list": [0]}));
    let (tree, problems) = evaluate(&json!({"view": nested}), &nested_values, size());
    assert!(
        problems.iter().any(|problem| problem.message.contains("12")),
        "each inside each is cut too: {problems:#?}"
    );
    assert!(depth_of(&tree) <= 12);

    let safe_values = Values::new(json!({
        "huge": 1e308,
        "max_i": i64::MAX,
        "min_i": i64::MIN
    }));
    let safe = eval_templates(
        &safe_values,
        &[
            "{huge|percent}",
            "{max_i|number}",
            "{min_i|number}",
            "{max_i|round}",
            "{max_i|time}",
            "{max_i|date}",
            "{max_i|ago}",
        ],
    );
    for text in &safe {
        assert!(!text.contains("NaN") && !text.contains("inf"), "finite text: {text}");
    }
    assert_eq!(safe[1].as_str(), "9 223 372 036 854 775 807");
    assert_eq!(safe[2].as_str(), "-9 223 372 036 854 775 808");

    let frame_children: Vec<Value> = (0..400usize)
        .map(|_| json!({"kind": "text", "value": {"kind": "fixed", "value": "x"}}))
        .collect();
    let frame_tree = json!({"kind": "column", "children": frame_children});
    let (frame, problems) = finish(frame_tree, &Limits::default());
    assert!(problems.iter().any(|problem| problem.message.contains("300")));
    assert!(frame_node_count(&frame.root) <= 300);

    let (frame, problems) = finish(json!({"kind": "sparkle"}), &Limits::default());
    assert!(problems.iter().any(|problem| problem.message.contains("unknown block")));
    assert!(matches!(&frame.root.block, Block::Space));

    let small = Limits {
        max_blocks: 3,
        ..Limits::default()
    };
    let (frame, problems) = finish(
        json!({"kind": "column", "children": [
            {"kind": "space"}, {"kind": "space"}, {"kind": "space"}, {"kind": "space"}
        ]}),
        &small,
    );
    assert!(problems.iter().any(|problem| problem.message.contains("3")));
    assert!(frame_node_count(&frame.root) <= 3);

    let mut frame_deep = json!({"kind": "space"});
    for _ in 0..20 {
        frame_deep = json!({"kind": "column", "children": [frame_deep]});
    }
    let (frame, problems) = finish(frame_deep, &Limits::default());
    assert!(problems.iter().any(|problem| problem.message.contains("12")));
    assert!(frame_depth(&frame.root) <= 12);

    let cut_text = "é".repeat(600);
    let (frame, problems) = finish(
        json!({"kind": "text", "value": {"kind": "fixed", "value": cut_text}, "label": cut_text}),
        &Limits::default(),
    );
    assert!(problems.is_empty());
    if let Block::Text { value, .. } = &frame.root.block {
        let au_contracts::widget::TextValue::Fixed(text) = value else {
            panic!("a fixed text");
        };
        assert_eq!(text.chars().count(), 500);
    } else {
        panic!("a text frame");
    }
    assert_eq!(
        frame.root.common.label.as_ref().map(|label| label.chars().count()),
        Some(500)
    );
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn example_evaluates_in_under_50_microseconds() {
    use au_widgets::blocks::Prepared;

    if cfg!(debug_assertions) {
        return;
    }
    let manifest = example_manifest();
    let values = example_values();
    let prepared = Prepared::new(&manifest);
    let size = size();
    let warm = std::time::Instant::now();
    while warm.elapsed() < std::time::Duration::from_millis(5) {
        let _ = prepared.evaluate(&values, size);
    }
    let rounds = 500u32;
    let start = std::time::Instant::now();
    for _ in 0..rounds {
        let _ = prepared.evaluate(&values, size);
    }
    let prepared_us = start.elapsed().as_secs_f64() * 1e6 / f64::from(rounds);
    assert!(
        prepared_us < 50.0,
        "the prepared example took {prepared_us:.1} µs per evaluation"
    );
    let start = std::time::Instant::now();
    for _ in 0..rounds {
        let _ = evaluate(&manifest, &values, size);
    }
    let plain_us = start.elapsed().as_secs_f64() * 1e6 / f64::from(rounds);
    assert!(plain_us < 50.0, "the example took {plain_us:.1} µs per evaluation");
}

#[cfg(not(target_family = "wasm"))]
mod random_cases {
    use au_contracts::home::Size;
    use proptest::prelude::*;
    use serde_json::{Map, Value, json};

    fn obj(pairs: Vec<(&str, Value)>) -> Value {
        let mut map = Map::new();
        for (key, value) in pairs {
            map.insert(key.to_string(), value);
        }
        Value::Object(map)
    }

    fn named(name: &'static str) -> Value {
        Value::String(name.to_string())
    }

    fn junk_text() -> BoxedStrategy<String> {
        prop::collection::vec(
            prop::sample::select(vec![
                'a', '1', '{', '}', '|', ':', '.', ',', '\'', '!', '<', '>', '=', ' ', '-',
            ]),
            0..12,
        )
        .prop_map(|chars| chars.into_iter().collect::<String>())
        .boxed()
    }

    pub(super) fn template_string() -> BoxedStrategy<String> {
        prop_oneof![
            Just("{playing.title}".to_string()),
            Just("{playing.artist} · {playing.album|or:Single}".to_string()),
            Just("{queue.left} {queue.left|plural:song,songs}".to_string()),
            Just("{library.tracks|number}".to_string()),
            Just("{item.title}".to_string()),
            Just("{index}".to_string()),
            Just("{live.progress}".to_string()),
            Just("{config.rows}".to_string()),
            Just("{size.w}x{size.h}".to_string()),
            Just("{playing.left|time}".to_string()),
            Just("{missing|or:Fallback|upper}".to_string()),
            junk_text(),
        ]
        .boxed()
    }

    fn condition_string() -> BoxedStrategy<String> {
        prop_oneof![
            Just("playing.active".to_string()),
            Just("!lyrics.line".to_string()),
            Just("queue.left > 0".to_string()),
            Just("item.track == playing.track".to_string()),
            Just("playing.source == 'local'".to_string()),
            junk_text(),
        ]
        .boxed()
    }

    fn scalar_value() -> BoxedStrategy<Value> {
        prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(Value::from),
            any::<f64>().prop_map(|n| if n.is_finite() {
                Value::from(n)
            } else {
                Value::from(0.0)
            }),
            junk_text().prop_map(Value::String),
        ]
        .boxed()
    }

    fn small_json() -> BoxedStrategy<Value> {
        let scalar = scalar_value();
        prop_oneof![
            scalar.clone(),
            prop::collection::vec(scalar.clone(), 0..4).prop_map(Value::Array),
            prop::collection::vec((junk_text(), scalar), 0..3).prop_map(|pairs| {
                let mut map = Map::new();
                for (key, value) in pairs {
                    map.insert(key, value);
                }
                Value::Object(map)
            }),
        ]
        .boxed()
    }

    pub(super) fn template_value() -> BoxedStrategy<Value> {
        prop_oneof![
            template_string().prop_map(Value::String),
            any::<i64>().prop_map(Value::from),
            Just(Value::Null),
            Just(Value::Bool(true)),
            Just(Value::Bool(false)),
        ]
        .boxed()
    }

    fn leaf_block() -> BoxedStrategy<Value> {
        prop_oneof![
            Just(obj(vec![("kind", named("space"))])),
            template_string().prop_map(|value| obj(vec![("kind", named("text")), ("value", Value::String(value))])),
            template_value().prop_map(|value| obj(vec![("kind", named("bar")), ("value", value)])),
            template_value().prop_map(|value| obj(vec![
                ("kind", named("cover")),
                ("of", value),
                ("size", Value::from(4.0))
            ])),
            condition_string().prop_map(|condition| obj(vec![
                ("kind", named("text")),
                ("value", Value::String("shown".to_string())),
                ("if", Value::String(condition))
            ])),
            template_string().prop_map(|name| obj(vec![("kind", named("icon")), ("name", Value::String(name))])),
            template_string().prop_map(|art| obj(vec![("kind", named("picture")), ("art", Value::String(art))])),
            template_value().prop_map(|value| obj(vec![("kind", named("chart")), ("values", value)])),
            template_value().prop_map(|value| obj(vec![("kind", named("stars")), ("value", value)])),
            template_string().prop_map(|style| obj(vec![("kind", named("spectrum")), ("style", Value::String(style))])),
            Just(obj(vec![("kind", named("lyric")), ("lines", Value::from(2))])),
            template_string().prop_map(|text| obj(vec![("kind", named("button")), ("text", Value::String(text))])),
            Just(obj(vec![
                ("kind", named("slider")),
                ("of", Value::String("volume".to_string()))
            ])),
            Just(obj(vec![
                ("kind", named("toggle")),
                ("of", Value::String("shuffle".to_string()))
            ])),
            Just(obj(vec![("kind", named("emblem")), ("size", Value::from(6.0))])),
            junk_text().prop_map(|name| obj(vec![("kind", named("mystery")), ("name", Value::String(name))])),
        ]
        .boxed()
    }

    fn block_strategy(depth: u32) -> BoxedStrategy<Value> {
        if depth == 0 {
            return leaf_block();
        }
        let child = block_strategy(depth - 1);
        prop_oneof![
            leaf_block(),
            prop::collection::vec(child.clone(), 0..3)
                .prop_map(|children| obj(vec![("kind", named("column")), ("children", Value::Array(children))])),
            prop::collection::vec(child.clone(), 0..3)
                .prop_map(|children| obj(vec![("kind", named("row")), ("children", Value::Array(children))])),
            prop::collection::vec(child.clone(), 0..3)
                .prop_map(|children| obj(vec![("kind", named("stack")), ("children", Value::Array(children))])),
            prop::collection::vec(child.clone(), 0..3).prop_map(|children| obj(vec![
                ("kind", named("grid")),
                ("columns", Value::from(2)),
                ("children", Value::Array(children))
            ])),
            prop::collection::vec(child.clone(), 0..3)
                .prop_map(|children| obj(vec![("kind", named("scroll")), ("children", Value::Array(children))])),
            prop::collection::vec(child.clone(), 0..2).prop_map(|children| obj(vec![
                ("kind", named("carousel")),
                ("every", Value::from(8.0)),
                ("children", Value::Array(children))
            ])),
            (template_string(), child.clone(), any::<bool>()).prop_map(|(input, show, with_empty)| {
                let mut fields = vec![("kind", named("each")), ("in", Value::String(input)), ("show", show)];
                if with_empty {
                    fields.push(("empty", obj(vec![("kind", named("text"))])));
                }
                obj(fields)
            }),
            (junk_text(), scalar_value()).prop_map(|(name, extra)| {
                obj(vec![
                    ("kind", named("mystery")),
                    ("name", Value::String(name)),
                    ("extra", extra),
                ])
            }),
        ]
        .boxed()
    }

    pub(super) fn manifest_strategy() -> BoxedStrategy<Value> {
        prop_oneof![
            block_strategy(2).prop_map(|view| obj(vec![("view", view)])),
            block_strategy(2).prop_map(|view| obj(vec![(
                "views",
                Value::Array(vec![obj(vec![
                    ("from", Value::Array(vec![Value::from(40.0), Value::from(20.0)])),
                    ("view", view)
                ])])
            )])),
            (block_strategy(1), block_strategy(1))
                .prop_map(|(a, b)| obj(vec![("view", a), ("views", Value::Array(vec![Value::Array(vec![b])]))])),
            template_string().prop_map(|kind| obj(vec![("view", obj(vec![("kind", Value::String(kind))]))])),
            Just(json!({"data": {"songs": {"from": "tracks", "sort": "added", "limit": 4}}})),
        ]
        .boxed()
    }

    pub(super) fn values_strategy() -> BoxedStrategy<Value> {
        let key = prop::sample::select(vec![
            "playing", "queue", "library", "stats", "songs", "groups", "items", "config", "size", "live", "item",
            "index", "missing",
        ]);
        prop::collection::vec((key, small_json()), 0..6)
            .prop_map(|pairs| {
                let mut map = Map::new();
                for (key, value) in pairs {
                    map.insert(key.to_string(), value);
                }
                Value::Object(map)
            })
            .boxed()
    }

    pub(super) fn size_strategy() -> BoxedStrategy<Size> {
        (any::<f32>(), any::<f32>())
            .prop_map(|(w, h)| Size {
                w: if w.is_finite() { w.abs().min(200.0) } else { 28.0 },
                h: if h.is_finite() { h.abs().min(200.0) } else { 22.0 },
            })
            .boxed()
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn random_manifests_never_panic() {
    use proptest::prelude::*;

    let mut runner = prop::test_runner::TestRunner::new(ProptestConfig {
        cases: 50_000,
        ..ProptestConfig::default()
    });
    let strategy = (
        random_cases::manifest_strategy(),
        random_cases::values_strategy(),
        random_cases::size_strategy(),
    );
    runner
        .run(&strategy, |(manifest, raw_values, size)| {
            let values = Values::new(raw_values).with_clock(Clock {
                now_ms: 1_700_000_000_000,
                utc_offset_min: 330,
            });
            let _ = check(&manifest);
            let _ = uses(&manifest);
            let (tree, _) = evaluate(&manifest, &values, size);
            let _ = finish(tree, &Limits::default());
            Ok(())
        })
        .expect("no random manifest panics");
}

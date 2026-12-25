//! Built-in library and playback widgets, as mounted by the app.
#![cfg(test)]

mod tiles;

use au_contracts::home::LayerMotion;
use au_contracts::widget::{Bind, Block, Node, TextValue, WidgetFrame, WidgetKind};
use au_widgets::{blocks, builtin};
use serde_json::{Value, json};
use tiles::{STATES, frame, golden, manifest};

const IDS: [&str; 8] = [
    "now-playing",
    "queues",
    "library",
    "mixes",
    "radio",
    "playlists",
    "sources",
    "downloads",
];

fn nodes(frame: &WidgetFrame) -> Vec<&Node> {
    fn visit<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
        out.push(node);
        match &node.block {
            Block::Column { children, .. }
            | Block::Row { children, .. }
            | Block::Stack { children }
            | Block::Scroll { children }
            | Block::Grid { children, .. } => {
                for child in children {
                    visit(child, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    visit(&frame.root, &mut out);
    out
}

fn words(frame: &WidgetFrame) -> Vec<&str> {
    nodes(frame)
        .into_iter()
        .filter_map(|node| match &node.block {
            Block::Text {
                value: TextValue::Fixed(text),
                ..
            } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn actions(frame: &WidgetFrame, name: &str) -> Vec<Value> {
    nodes(frame)
        .into_iter()
        .filter_map(|n| blocks::press_action(n.common.press.as_deref()?))
        .filter(|a| a.name == name)
        .map(|a| a.args)
        .collect()
}

fn covers(frame: &WidgetFrame) -> Vec<i64> {
    nodes(frame)
        .into_iter()
        .filter_map(|node| match &node.block {
            Block::Cover { of: Some(id), .. } => Some(id.0),
            _ => None,
        })
        .collect()
}

#[test]
fn frames_in_every_state() {
    for id in IDS {
        let raw = manifest(id);
        let problems = blocks::check(&raw);
        assert!(problems.is_empty(), "{id}: {problems:?}");
        let widget = builtin::find(id).expect("built in").manifest().expect("manifest");
        assert_eq!(widget.kind, WidgetKind::Blocks);
        for state in STATES {
            golden(id, [widget.default.w, widget.default.h], state);
        }
        for size in [[widget.max.w, widget.max.h], [widget.min.w, widget.min.h], [14., 7.5]] {
            golden(id, size, "normal");
        }
        if id == "playlists" {
            let size = [widget.max.w, widget.max.h];
            let selected = frame(id, size, "normal", json!({"playlist":2,"rows":4}));
            tiles::snapshot(id, size, "selected", &selected);
        }
        for state in STATES {
            let phone = frame(id, [14., 7.5], state, json!({}));
            let content = nodes(&phone);
            assert!(
                content
                    .iter()
                    .any(|n| matches!(n.block, Block::Text { .. } | Block::Button { .. })),
                "{id} {state}"
            );
            if state == "normal" {
                let lines: u16 = content
                    .iter()
                    .map(|n| match n.block {
                        Block::Text { lines, .. } => u16::from(lines),
                        _ => 0,
                    })
                    .sum();
                assert!(lines >= 2, "{id} needs a second line or a number with its label");
            }
            for n in content {
                if n.common.press.is_some() || matches!(n.block, Block::Slider { .. } | Block::Toggle { .. }) {
                    assert!(
                        n.common.label.as_deref().is_some_and(|s| !s.is_empty()),
                        "{id} {state}: {n:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn every_widget_has_an_emblem() {
    for id in IDS {
        let widget = builtin::find(id).expect("built in").manifest().expect("manifest");
        let emblem = widget.emblem.expect("emblem");
        assert!(
            emblem
                .layers
                .iter()
                .any(|l| l.motion != LayerMotion::Still && l.by != 0.),
            "{id}"
        );
    }
}

#[test]
fn now_playing_grows() {
    let small = frame("now-playing", [30., 14.], "normal", json!({}));
    assert_eq!(covers(&small), [1]);
    assert!(words(&small).contains(&"Copper rain") && words(&small).contains(&"Iris Vale"));
    assert_eq!(actions(&small, "playback.toggle").len(), 1);
    assert_eq!(actions(&small, "playback.next").len(), 1);
    assert!(nodes(&small).iter().any(|n| matches!(n.block, Block::Bar { .. })));
    assert!(
        !nodes(&small)
            .iter()
            .any(|n| matches!(n.block, Block::Slider { .. } | Block::Toggle { .. }))
    );
    assert!(actions(&small, "queue.jump").is_empty());

    let large = frame("now-playing", [80., 40.], "normal", json!({}));
    assert_eq!(covers(&large), [1, 2, 3, 4, 5, 6]);
    for target in [Bind::Position, Bind::Volume] {
        assert!(
            nodes(&large)
                .iter()
                .any(|n| matches!(&n.block, Block::Slider { of, .. } if *of == target))
        );
    }
    assert_eq!(actions(&large, "playback.previous").len(), 1);
    assert_eq!(
        actions(&large, "queue.jump"),
        (102..=106).map(|item| json!({"item":item})).collect::<Vec<_>>()
    );
    let idle = frame("now-playing", [84., 24.], "idle", json!({}));
    assert_eq!(covers(&idle), [2, 3, 4]);
    assert_eq!(actions(&idle, "playback.play").len(), 1);
    let empty = frame("now-playing", [84., 24.], "empty", json!({}));
    assert!(actions(&empty, "app.open").contains(&json!({"page":"sources"})));
}

#[test]
fn radio_has_two_halves() {
    for size in [[42., 10.], [32., 9.], [14., 7.5]] {
        let tuner = frame("radio", size, "normal", json!({}));
        assert_eq!(
            actions(&tuner, "queue.play"),
            [json!({"mix":"songRadio:1"}), json!({"list":"songs","shuffle":true})]
        );
        let buttons: Vec<_> = nodes(&tuner)
            .into_iter()
            .filter(|n| {
                n.common
                    .label
                    .as_deref()
                    .is_some_and(|s| matches!(s, "From this song" | "Shuffle everything"))
            })
            .collect();
        assert_eq!(buttons.len(), 2);
        assert_eq!(buttons[0].common.grow, buttons[1].common.grow);
        assert!(buttons[0].common.grow > 0.);
        assert_eq!(actions(&frame("radio", size, "idle", json!({})), "queue.play").len(), 1);
    }
}

#[test]
fn sources_badge() {
    for (state, badge) in [
        ("normal", None),
        ("idle", Some("Sign in to Moon pier")),
        ("offline", Some("Reconnect Moon pier")),
    ] {
        let tile = frame("sources", [28., 12.], state, json!({}));
        let warnings: Vec<_> = nodes(&tile)
            .into_iter()
            .filter(|n| n.common.label.as_deref() == Some("Open source settings"))
            .collect();
        assert_eq!(warnings.len(), usize::from(badge.is_some()));
        if let Some(message) = badge {
            assert!(words(&tile).contains(&message));
            let action = blocks::press_action(warnings[0].common.press.as_deref().expect("press")).expect("action");
            assert_eq!(action.name, "app.open");
            assert_eq!(action.args, json!({"page":"sources"}));
        }
    }
}

#[test]
fn settings_change_the_content() {
    let player = |config| frame("now-playing", [80., 40.], "normal", config);
    let right = player(json!({"side":"right"}));
    let order = nodes(&right);
    assert!(
        order
            .iter()
            .position(|n| matches!(n.block, Block::Text { .. }))
            .expect("title")
            < order
                .iter()
                .position(|n| matches!(n.block, Block::Cover { .. }))
                .expect("art")
    );
    assert!(actions(&player(json!({"controls":false})), "playback.toggle").is_empty());
    for count in 0..=5 {
        assert_eq!(actions(&player(json!({"next":count})), "queue.jump").len(), count);
    }
    for count in ["songs", "albums", "artists", "hours"] {
        assert!(words(&frame("library", [54., 14.], "normal", json!({"count":count}))).contains(&count));
    }
    for (sort, first) in [("added", 1), ("lastPlayed", 14), ("playCount", 12)] {
        assert_eq!(
            covers(&frame("library", [54., 14.], "normal", json!({"sort":sort})))[0],
            first
        );
    }
    let mix = frame("mixes", [42., 18.], "normal", json!({"lead":"Second"}));
    assert!(words(&mix).contains(&"Recently added"));
    assert_eq!(covers(&mix).last(), Some(&5));
    let radio = frame(
        "radio",
        [42., 10.],
        "normal",
        json!({"left":"Shuffle everything","right":"From this song"}),
    );
    assert_eq!(
        actions(&radio, "queue.play"),
        [json!({"list":"songs","shuffle":true}), json!({"mix":"songRadio:1"})]
    );
    let playlist = |config| frame("playlists", [44., 38.], "normal", config);
    assert!(words(&playlist(json!({}))).contains(&"Roof garden"));
    let selected = playlist(json!({"playlist":2,"rows":2}));
    assert_eq!(covers(&selected), [9, 10, 11, 12, 9, 10]);
    let named = playlist(json!({"playlist":{"id":2,"name":"Tram lights"},"rows":2}));
    assert_eq!(named.root, selected.root);
    assert!(words(&selected).contains(&"Tram lights"));
    assert!(words(&selected).contains(&"Apricot night"));
    assert_eq!(
        actions(&selected, "queue.play")
            .iter()
            .filter(|a| a.get("start").is_some())
            .count(),
        2
    );
    let one = frame("sources", [28., 12.], "normal", json!({"source":2}));
    assert!(words(&one).contains(&"Moon pier") && !words(&one).contains(&"On device"));
    assert_eq!(
        one.root,
        frame("sources", [28., 12.], "normal", json!({"source":{"id":2}})).root
    );
}

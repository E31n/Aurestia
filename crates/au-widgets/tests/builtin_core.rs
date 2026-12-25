//! Built-in library and playback widgets, as mounted by the app.
#![cfg(test)]

mod tiles;

use au_contracts::home::LayerMotion;
use au_contracts::theme::Rgba;
use au_contracts::widget::{Bind, Block, Color, Node, TextValue, WidgetFrame, WidgetKind};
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
<<<<<<< HEAD
=======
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
>>>>>>> develop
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

    for size in [[60., 22.], [84., 24.], [80., 40.], [96., 46.]] {
        let player = frame("now-playing", size, "normal", json!({}));
        let content = nodes(&player);
        assert!(content.iter().any(|n| matches!(
            &n.block, Block::Spectrum { style, bars: 30, .. } if style == "bars"
        )));
        assert!(content.iter().any(|n| matches!(
            n.block, Block::Cover { of: Some(_), size: side } if side >= size[1]
        )));
        assert!(!content.iter().any(|n| matches!(n.block, Block::Bar { .. })));
        for n in content {
            if let Block::Slider { color, .. } = &n.block {
                assert_eq!(*color, Color::Fixed(Rgba(0)));
            }
        }
        assert!(!words(&player).iter().any(|text| text.contains("FLAC")));
    }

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
fn queue_viewport_holds_whole_rows() {
    for (size, visible) in [([20., 16.], 2.), ([36., 30.], 4.), ([44., 44.], 7.)] {
        let ticket = frame("queues", size, "normal", json!({}));
        let content = nodes(&ticket);
        assert!(words(&ticket).contains(&"7 next"));
        let viewport = content
            .iter()
            .find(|n| matches!(n.block, Block::Scroll { .. }))
            .expect("queue list");
        let first = content
            .iter()
            .find(|n| n.common.label.as_deref() == Some("Play Gull atlas"))
            .expect("first song");
        let rows = viewport.common.h.expect("viewport height") / first.common.h.expect("row height");
        assert!((rows - visible).abs() < 0.001);
    }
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
<<<<<<< HEAD
=======
        let labels = words(&tuner);
        if size[0] >= 32. {
            assert!(labels.contains(&"Copper rain"));
            assert!(labels.contains(&"From this song") && labels.contains(&"Shuffle all"));
            let marks = nodes(&tuner).into_iter().filter(|n| n.common.w == Some(0.18)).count();
            assert_eq!(marks, 7);
        } else {
            assert!(labels.contains(&"Radio") && labels.contains(&"Shuffle"));
        }
>>>>>>> develop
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
<<<<<<< HEAD
=======
        let pills = nodes(&tile)
            .into_iter()
            .filter(|n| n.common.fill == Some(Color::Token("surface".into())) && n.common.h == Some(5.5))
            .count();
        assert_eq!(pills, 2);
>>>>>>> develop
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
fn shelf_hand_and_download_progress() {
    let shelf = frame("library", [54., 14.], "normal", json!({}));
    assert!(words(&shelf).contains(&"Copper rain"));
    assert!(nodes(&shelf).iter().any(|n| n.common.h == Some(0.15)));
    let hand = frame("mixes", [42., 18.], "normal", json!({}));
    assert_eq!(actions(&hand, "queue.play").len(), 3);
    let angles: Vec<_> = nodes(&hand)
        .into_iter()
        .filter_map(|n| match n.block {
            Block::Cover { size, .. } => {
                assert_eq!(size, 11.5);
                Some(n.common.turn)
            }
            _ => None,
        })
        .collect();
    assert_eq!(angles, [-9., 9., 0.]);
    for state in ["normal", "idle"] {
        let downloads = frame("downloads", [14., 14.], state, json!({}));
        assert!(words(&downloads).contains(&"saved"));
        assert_eq!(words(&downloads).contains(&"2 on the way"), state == "normal");
        let bar = nodes(&downloads).iter().any(|n| matches!(n.block, Block::Bar { .. }));
        assert_eq!(bar, state == "normal");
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
<<<<<<< HEAD
    for (sort, first) in [("added", 1), ("lastPlayed", 14), ("playCount", 12)] {
        assert_eq!(
            covers(&frame("library", [54., 14.], "normal", json!({"sort":sort})))[0],
            first
        );
=======
    for (sort, first) in [
        ("added", "Play Copper rain"),
        ("lastPlayed", "Play Linen signal"),
        ("playCount", "Play Nine moths"),
    ] {
        let shelf = frame("library", [54., 14.], "normal", json!({"sort":sort}));
        assert!(covers(&shelf).is_empty());
        let spines = actions(&shelf, "queue.play");
        assert_eq!(spines.len(), 8);
        for (index, args) in spines.iter().enumerate() {
            assert_eq!(args, &json!({"list":sort,"start":index}));
        }
        let label = nodes(&shelf)
            .into_iter()
            .find(|n| n.common.w == Some(5.) && n.common.press.is_some())
            .and_then(|n| n.common.label.as_deref());
        assert_eq!(label, Some(first));
>>>>>>> develop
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

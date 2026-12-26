//! Built-in library and playback widgets, as mounted by the app.
#![cfg(test)]

mod tiles;

use au_contracts::home::{LayerMotion, Size};
use au_contracts::theme::Rgba;
use au_contracts::widget::{Bind, Block, Color, Node, TextValue, WidgetFrame, WidgetKind};
use au_widgets::{blocks, builtin};
use serde_json::{Value, json};
use tiles::{STATES, frame, golden, manifest};

const IDS: [&str; 14] = [
    "now-playing",
    "queues",
    "library",
    "mixes",
    "radio",
    "playlists",
    "sources",
    "downloads",
    "top",
    "recent",
    "artists",
    "favourites",
    "sleep",
    "ambient",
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

    for size in [[60., 22.], [84., 24.], [80., 40.], [96., 46.]] {
        let player = frame("now-playing", size, "normal", json!({}));
        let content = nodes(&player);
        // A record that turns into its own spectrum, or the whole cover where there is room.
        let record = size[1] < 40.;
        let style = if record { "burst" } else { "bars" };
        assert!(
            content
                .iter()
                .any(|n| matches!(&n.block, Block::Spectrum { style: s, .. } if s == style))
        );
        assert!(content.iter().any(|n| match n.block {
            Block::Cover {
                of: Some(_),
                size: side,
            } if record => n.common.round == side / 2.,
            Block::Cover {
                of: Some(_),
                size: side,
            } => side >= size[1],
            _ => false,
        }));
        assert!(!content.iter().any(|n| matches!(n.block, Block::Bar { .. })));
        for n in content {
            if let Block::Slider { color, .. } = &n.block {
                assert_eq!(*color, Color::Fixed(Rgba(0)));
            }
        }
        assert!(!words(&player).iter().any(|text| text.contains("FLAC")));
    }

    let record = frame("now-playing", [65.5, 23.], "normal", json!({}));
    assert_eq!(covers(&record), [1, 2, 3], "what plays and the two after it");
    assert_eq!(actions(&record, "queue.jump").len(), 2);
    let keys: Vec<_> = nodes(&record)
        .into_iter()
        .filter_map(|n| n.common.key.as_deref())
        .collect();
    assert_eq!(keys, ["1:0:101:1", "1:0:102:2", "1:0:103:3"]);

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
    for (size, visible) in [([36., 30.], 4.), ([44., 44.], 7.)] {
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
    for size in [[42., 14.], [42., 10.], [32., 9.], [14., 7.5]] {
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
        let labels = words(&tuner);
        if size[0] >= 32. {
            assert!(labels.contains(&"Shuffle all"));
            if size[1] < 12. {
                assert!(labels.contains(&"Copper rain") && labels.contains(&"From this song"));
            }
        } else {
            assert!(labels.contains(&"Radio") && labels.contains(&"Shuffle"));
        }
        assert_eq!(buttons.len(), 2);
        assert_eq!(buttons[0].common.grow, buttons[1].common.grow);
        assert!(buttons[0].common.grow > 0.);
        assert_eq!(actions(&frame("radio", size, "idle", json!({})), "queue.play").len(), 1);
    }
}

#[test]
fn sources_say_who_needs_help() {
    for (state, says) in [
        ("normal", "All online"),
        ("idle", "1 need you"),
        ("offline", "1 need you"),
    ] {
        let tile = frame("sources", [28., 12.], state, json!({}));
        assert!(words(&tile).contains(&says), "{state}: {:?}", words(&tile));
        assert!(actions(&tile, "app.open").contains(&json!({"page":"sources"})));
    }
    let empty = frame("sources", [28., 12.], "empty", json!({}));
    assert!(words(&empty).contains(&"Add one"));
}

/// Every poster has a drawing or real covers on one side, and a title with a fact on the other.
#[test]
fn posters_have_a_drawing_a_title_and_a_fact() {
    for (id, size, title, fact) in [
        ("queues", [29., 15.6], "Queues", "Gull atlas"),
        ("library", [35.4, 15.6], "Library", "14"),
        ("mixes", [25., 15.6], "Mixes", "Most played"),
        ("radio", [35.4, 15.6], "Vibe radio", "from this song"),
        ("playlists", [23., 15.6], "Playlists", "Roof garden"),
        ("sources", [23., 15.6], "Sources", "All online"),
        ("downloads", [14.3, 15.6], "Saved", "songs"),
        ("top", [30.5, 21.], "On repeat", "plays"),
        ("recent", [30.5, 15.], "Play again", ""),
        ("artists", [30.5, 16.6], "Artists", "Iris Vale"),
        ("favourites", [23., 15.6], "Loved", ""),
        ("sleep", [23., 15.6], "Sleep", "30"),
        ("ambient", [23., 15.], "Ambient", "Rain, fire, waves…"),
    ] {
        let tile = frame(id, size, "normal", json!({}));
        let drawn = nodes(&tile)
            .iter()
            .any(|n| matches!(n.block, Block::Emblem { .. } | Block::Cover { of: Some(_), .. }));
        let words = words(&tile);
        assert!(drawn, "{id} has a drawing");
        assert!(words.contains(&title), "{id}: {words:?}");
        assert!(words.iter().any(|w| w.contains(fact)), "{id}: {words:?}");
    }
}

#[test]
fn ambient_switches_work_with_or_without_music() {
    let switches = [
        ("Rain", "rain", "cloud-rain"),
        ("Fire", "fire", "bonfire"),
        ("Waves", "waves", "water"),
        ("Wind", "wind", "wind"),
        ("Brown noise", "brown-noise", "soundwave"),
        ("Vinyl crackle", "vinyl", "vinyl"),
        ("Café", "cafe", "cup-hot"),
        ("Train", "train", "tram"),
    ];
    for (size, count, status) in [([20., 12.], 8, "Rain, fire, waves…"), ([13., 8.], 4, "Off")] {
        for state in ["normal", "idle", "empty"] {
            let tile = frame("ambient", size, state, json!({}));
            assert_eq!(words(&tile), ["Ambient", status]);
            assert_eq!(actions(&tile, "app.open"), [json!({"page":"ambient"})]);
            let controls: Vec<_> = nodes(&tile)
                .into_iter()
                .filter_map(|node| match &node.block {
                    Block::Toggle {
                        of: Bind::Ambient { sound },
                        icon,
                        ..
                    } => Some((
                        node.common.label.as_deref().expect("spoken label"),
                        sound.as_str(),
                        icon.as_deref().expect("sound icon"),
                    )),
                    _ => None,
                })
                .collect();
            assert_eq!(controls, &switches[..count]);
        }
    }
}

#[test]
fn ambient_names_the_active_sounds() {
    let values = blocks::Values::new(json!({"sound": {"ambient": [
        {"sound": "rain", "volume": 0.4},
        {"sound": "wind", "volume": 0.7}
    ]}}));
    let raw = manifest("ambient");
    for (size, expected) in [
        (Size { w: 23., h: 15. }, vec!["Ambient", "Rain", ",", "Wind"]),
        (Size { w: 13., h: 8. }, vec!["Ambient", "On"]),
    ] {
        let (tree, problems) = blocks::evaluate(&raw, &values, size);
        assert!(problems.is_empty(), "{problems:?}");
        let (tile, problems) = au_widgets::frame::finish(tree, &au_widgets::frame::Limits::default());
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(words(&tile), expected);
    }
}

#[test]
fn mixes_and_download_progress() {
    let hand = frame("mixes", [42., 18.], "normal", json!({}));
    assert_eq!(actions(&hand, "queue.play").len(), 3);
    for state in ["normal", "idle"] {
        let downloads = frame("downloads", [14., 14.], state, json!({}));
        assert!(words(&downloads).contains(&"Saved"));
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
        for size in [[54., 14.], [64., 17.]] {
            let tile = frame("library", size, "normal", json!({"count":count}));
            assert!(words(&tile).iter().any(|w| w.starts_with(count)), "{count} {size:?}");
        }
    }
    for (sort, first) in [
        ("added", "Play Copper rain"),
        ("lastPlayed", "Play Linen signal"),
        ("playCount", "Play Nine moths"),
    ] {
        let shelf = frame("library", [64., 17.], "normal", json!({"sort":sort}));
        assert!(covers(&shelf).is_empty());
        let spines = actions(&shelf, "queue.play");
        assert!(spines.len() >= 8, "{sort}");
        for (index, args) in spines.iter().enumerate() {
            assert_eq!(args, &json!({"list":sort,"start":index}));
        }
        let label = nodes(&shelf)
            .into_iter()
            .find(|n| n.common.w == Some(5.) && n.common.press.is_some())
            .and_then(|n| n.common.label.as_deref());
        assert_eq!(label, Some(first));
    }
    let mix = frame("mixes", [42., 18.], "normal", json!({"lead":"Second"}));
    assert!(words(&mix).contains(&"Recently added"));
    assert_eq!(covers(&mix).last(), Some(&5));
    let poster = frame("mixes", [25., 15.6], "normal", json!({"lead":"Second"}));
    assert!(words(&poster).contains(&"Recently added"));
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

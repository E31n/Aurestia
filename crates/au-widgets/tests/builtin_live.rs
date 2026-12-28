//! Live lobby tiles through the block host, with fixed time and library data.
#![cfg(test)]

mod tiles;

use std::sync::Arc;

use au_contracts::engine::{EngineApi as _, Intent, PlaybackIntent, Query, QueryResult, SleepMode, Slices, UiRequest};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{Action, ArtRef, ArtState, LayerMotion, Size, TileActions};
use au_contracts::nav::RouteKind;
use au_contracts::rt::BoxFut;
use au_contracts::widget::{
    Bind, Block, ChartStyle, Enter, Live, Node, NumberValue, TextValue, WidgetFrame, WidgetKind,
};
use au_testkit::FakeEngine;
use au_widgets::catalog::{self, AppData, Resolved};
use au_widgets::{blocks, builtin};
use serde_json::{Value, json};
use tiles::{STATES, frame, golden, manifest};

const IDS: [&str; 11] = [
    "greeting",
    "news",
    "ring",
    "stats",
    "bookmarks",
    "clock",
    "visualizer",
    "picture",
    "shortcut",
    "hud-actions",
    "hud-status",
];
const PHONE: [f32; 2] = [14., 7.5];

fn nodes(tile: &WidgetFrame) -> Vec<&Node> {
    fn visit<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
        out.push(node);
        match &node.block {
            Block::Column { children, .. }
            | Block::Row { children, .. }
            | Block::Stack { children }
            | Block::Ring { children, .. }
            | Block::Scroll { children }
            | Block::Carousel { children, .. } => {
                for child in children {
                    visit(child, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    visit(&tile.root, &mut out);
    out
}

fn words(tile: &WidgetFrame) -> Vec<&str> {
    nodes(tile)
        .into_iter()
        .filter_map(|n| match &n.block {
            Block::Text {
                value: TextValue::Fixed(s),
                ..
            } => Some(s.as_str()),
            _ => None,
        })
        .collect()
}

fn actions(tile: &WidgetFrame) -> Vec<Action> {
    nodes(tile)
        .into_iter()
        .filter_map(|n| {
            let id = n.common.press.as_deref()?;
            Some(blocks::press_action(id).expect("block action"))
        })
        .collect()
}

#[test]
fn frames_in_every_state() {
    for id in IDS {
        let problems = blocks::check(&manifest(id));
        assert!(problems.is_empty(), "{id}: {problems:?}");
        let widget = builtin::find(id).expect("built in").manifest().expect("valid manifest");
        assert_eq!(widget.kind, WidgetKind::Blocks);
        for size in [
            widget.max,
            widget.default,
            widget.min,
            Size {
                w: PHONE[0],
                h: PHONE[1],
            },
        ] {
            let size = [size.w, size.h];
            golden(id, size, "normal");
            for state in STATES {
                let tile = frame(id, size, state, json!({}));
                let content = nodes(&tile);
                assert!(
                    content.iter().any(|n| matches!(
                        n.block,
                        Block::Text { .. } | Block::Spectrum { .. } | Block::Slider { .. } | Block::Button { .. }
                    )),
                    "{id} {state} {size:?}"
                );
                for n in content {
                    if n.common.press.is_some()
                        || n.common.hold.is_some()
                        || matches!(
                            n.block,
                            Block::Toggle { .. } | Block::Slider { .. } | Block::Button { .. }
                        )
                    {
                        assert!(
                            n.common.label.as_deref().is_some_and(|s| !s.is_empty()),
                            "{id} {state}: {n:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn every_widget_has_an_emblem() {
    for id in IDS {
        let info = builtin::find(id).expect("widget").manifest().expect("manifest");
        let emblem = info.emblem.expect("emblem");
        assert!(
            emblem
                .layers
                .iter()
                .any(|l| l.motion != LayerMotion::Still && l.by != 0.),
            "{id}"
        );
    }
}

// Change the wall clock or remove the battery without changing the shared library fixture.
struct Device {
    engine: Arc<FakeEngine>,
    hour: i64,
}

impl AppData for Device {
    fn slices(&self) -> &Slices {
        self.engine.slices()
    }

    fn unix_ms(&self) -> i64 {
        self.hour * 3_600_000
    }

    fn query(&self, _: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        Box::pin(std::future::ready(Err(CoreError::new(
            ErrorCode::Unsupported,
            "no library",
        ))))
    }

    fn art(&self, _: &ArtRef) -> ArtState {
        ArtState::Loading {
            fallback: String::new(),
        }
    }
}

fn with_system(id: &str, [w, h]: [f32; 2], system: Value) -> WidgetFrame {
    let values = blocks::Values::new(json!({"system":system,"sound":{"output":"headphones"}}));
    let (tree, problems) = blocks::evaluate(&manifest(id), &values, Size { w, h });
    assert!(problems.is_empty(), "{problems:?}");
    let (tile, problems) = au_widgets::frame::finish(tree, &au_widgets::frame::Limits::default());
    assert!(problems.is_empty(), "{problems:?}");
    tile
}

#[test]
fn greeting_fits_the_time_of_day() {
    for (hour, expected) in [
        (7, "Good morning"),
        (12, "Good afternoon"),
        (19, "Good evening"),
        (23, "Good night"),
    ] {
        let device = Device {
            engine: FakeEngine::new(),
            hour,
        };
        let system = catalog::topic("system", &device).expect("device time");
        let tile = with_system("greeting", PHONE, system);
        assert_eq!(words(&tile), [expected]);
        assert_eq!(nodes(&tile).iter().filter(|n| n.common.enter == Enter::Type).count(), 1);
    }
    let own = frame("greeting", PHONE, "idle", json!({"text":"Welcome back, Rue"}));
    assert_eq!(words(&own), ["Welcome back, Rue"]);
    assert!(nodes(&own).iter().any(|n| n.common.enter == Enter::Type));
}

#[test]
fn news_rotates_every_8_s() {
    for size in [[46., 14.], PHONE] {
        let news = frame("news", size, "normal", json!({}));
        let Block::Carousel { every_s, children } = &news.root.block else {
            panic!("carousel")
        };
        assert_eq!(*every_s, 8.);
        assert_eq!(children.len(), 3);
        for reason in ["Just added", "On this day", "Last played"] {
            assert!(words(&news).contains(&reason));
        }
        let pages: Vec<_> = actions(&news)
            .into_iter()
            .map(|action| {
                assert_eq!(action.name, "queue.play");
                action.args
            })
            .collect();
        assert_eq!(
            pages,
            [json!({"track":1}), json!({"mix":"onThisDay"}), json!({"track":14})]
        );
    }
    let empty = frame("news", PHONE, "empty", json!({}));
    assert_eq!(words(&empty), ["Add music"]);
    assert_eq!(actions(&empty)[0].args, json!({"page":"sources"}));
}

fn gauge(tile: &WidgetFrame) -> NumberValue {
    let values: Vec<_> = nodes(tile)
        .iter()
        .filter_map(|n| match n.block {
            Block::Ring { value, .. } => Some(value),
            _ => None,
        })
        .collect();
    assert_eq!(values.len(), 1);
    values[0]
}

#[test]
fn ring_modes() {
    let ring = |config| frame("ring", [16., 16.], "normal", config);
    let today = ring(json!({}));
    assert_eq!(words(&today), ["52", "minutes today"]);
    assert_eq!(gauge(&today), NumberValue::Fixed(52. / 60.));
    for goal in (15..=120).step_by(15) {
        let tile = ring(json!({"goal":goal}));
        assert_eq!(gauge(&tile), NumberValue::Fixed((52. / goal as f32).min(1.)));
    }
    let streak = ring(json!({"shows":"streak"}));
    assert_eq!(words(&streak), ["25", "days in a row"]);
    assert_eq!(gauge(&streak), NumberValue::Fixed(25. / 28.));
    for (mode, live, label) in [("progress", Live::Progress, "played"), ("left", Live::Left, "left")] {
        let tile = ring(json!({"shows":mode}));
        assert_eq!(gauge(&tile), NumberValue::Live(Live::Progress));
        assert_eq!(words(&tile), [label]);
        assert!(nodes(&tile).iter().any(|n| matches!(n.block,
            Block::Text { value: TextValue::Live(v), .. } if v == live
        )));
        assert_eq!(
            words(&frame("ring", PHONE, "idle", json!({"shows":mode}))),
            ["Play a song"]
        );
    }
}

#[test]
fn shortcut_runs_any_action() {
    let tile = frame("shortcut", PHONE, "normal", json!({"text":"Nap","icon":"moon"}));
    assert_eq!(words(&tile), ["Nap"]);
    assert!(
        nodes(&tile)
            .iter()
            .any(|n| matches!(&n.block, Block::Icon { name, .. } if name == "moon"))
    );
    // The stage falls through to TileActions only when no child consumes the tap.
    assert!(actions(&tile).is_empty());
    let device = Device {
        engine: FakeEngine::new(),
        hour: 23,
    };
    let run = |tap| {
        let actions: TileActions = serde_json::from_value(json!({"tap":tap})).expect("tile tap");
        catalog::resolve(&actions.tap.expect("action"), &device).expect("resolved tap")
    };
    assert_eq!(
        run(json!({"name":"sound.sleep","args":{"minutes":30}})),
        Resolved::Intent(Intent::Playback(PlaybackIntent::Sleep {
            mode: SleepMode::After { minutes: 30 }
        }))
    );
    assert!(matches!(run(json!({"name":"app.open","args":{"page":"stats"}})),
        Resolved::Screen(UiRequest::Open { route }) if route.kind == RouteKind::Stats));
}

/// The battery has a separate reading even on the narrow layout. The other control opens Sound.
#[test]
fn hud_battery_only_on_battery_devices() {
    let icons = |tile: &WidgetFrame| {
        nodes(tile)
            .into_iter()
            .filter_map(|n| match &n.block {
                Block::Icon { name, .. } if name.starts_with("battery") => Some(name.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for size in [[26., 5.], PHONE, [36., 5.]] {
        let device =
            |battery, charging| with_system("hud-status", size, json!({"battery":battery,"charging":charging}));
        let none = device(Value::Null, false);
        assert!(words(&none).is_empty() && icons(&none).is_empty());
        for (level, charging, icon) in [
            (0, false, "battery-low"),
            (20, false, "battery-half"),
            (73, false, "battery-full"),
            (73, true, "battery-charge"),
        ] {
            let tile = device(json!(level), charging);
            assert_eq!(icons(&tile), [icon]);
            assert_eq!(words(&tile), [format!("{level}%")]);
            let battery = format!("Battery {level}%");
            assert!(
                nodes(&tile)
                    .iter()
                    .any(|node| node.common.label.as_deref() == Some(battery.as_str()))
            );
            assert!(
                nodes(&tile)
                    .iter()
                    .any(|node| node.common.label.as_deref() == Some("Sound settings") && node.common.press.is_some())
            );
            assert!(
                nodes(&tile)
                    .iter()
                    .any(|node| matches!(&node.block, Block::Icon { name, .. } if name == "tuning-2"))
            );
        }
        let charged = nodes(&none);
        assert!(
            charged
                .iter()
                .any(|n| matches!(n.block, Block::Slider { of: Bind::Volume, .. }))
        );
        assert!(charged.iter().any(|n| matches!(
            n.block,
            Block::Text {
                value: TextValue::Live(Live::Volume),
                ..
            }
        )));
    }
}

#[test]
fn eye_button_hides_the_tiles() {
    let device = Device {
        engine: FakeEngine::new(),
        hour: 12,
    };
    for size in [[22., 5.], PHONE, [21., 5.5]] {
        let tile = frame("hud-actions", size, "normal", json!({}));
        let buttons = actions(&tile);
        assert_eq!(buttons.len(), 5);
        assert_eq!(buttons[0].args, json!({"page":"search"}));
        assert_eq!(buttons[1].name, "app.command");
        assert_eq!(buttons[1].args, json!({"id":"home.loosen"}));
        assert_eq!(buttons[2].name, "home.hideTiles");
        assert!(matches!(catalog::resolve(&buttons[2], &device),
            Ok(Resolved::Screen(UiRequest::Command { id, .. })) if id == "home.hideTiles"));
        assert_eq!(buttons[3].args, json!({"page":"customise"}));
        assert_eq!(buttons[4].args, json!({"page":"settings"}));
    }
}

#[test]
fn newest_bookmark_seeks_only_its_own_track() {
    let mark = frame("bookmarks", PHONE, "normal", json!({}));
    assert_eq!(words(&mark), ["0:47", "Brass entrance"]);
    assert_eq!(actions(&mark)[0].name, "playback.seek");
    assert_eq!(actions(&mark)[0].args["to"].as_f64(), Some(47.));
    let idle = frame("bookmarks", PHONE, "idle", json!({}));
    assert_eq!(actions(&idle)[0].name, "queue.play");
    assert_eq!(actions(&idle)[0].args, json!({"track":1, "at":47.0}));
    let wide = frame("bookmarks", [20., 26.], "normal", json!({}));
    assert_eq!(actions(&wide)[0].args, json!({"track":1, "at":47.0}));
}

#[test]
fn week_hours_and_days() {
    for (size, heat) in [([30., 12.], true), ([46., 24.], true), (PHONE, false)] {
        let stats = frame("stats", size, "normal", json!({}));
        assert!(words(&stats).contains(&"3 h 52 min"));
        let charts: Vec<_> = nodes(&stats)
            .into_iter()
            .filter_map(|n| match &n.block {
                Block::Chart { values, style, .. } => Some((*style, values.len())),
                _ => None,
            })
            .collect();
        assert_eq!(charts[0], (ChartStyle::Bars, 24));
        assert_eq!(charts.get(1).copied(), heat.then_some((ChartStyle::Heat, 28)));
    }
}

#[test]
fn clock_and_spectrum_settings() {
    assert_eq!(
        words(&frame("clock", PHONE, "normal", json!({}))),
        ["23:30", "Friday, 25 December"]
    );
    for count in (8_u8..=128).step_by(4) {
        let tile = frame("visualizer", PHONE, "normal", json!({"style":"strings","bars":count}));
        let spectra: Vec<_> = nodes(&tile)
            .into_iter()
            .filter_map(|n| match &n.block {
                Block::Spectrum { style, bars, .. } => Some((style.as_str(), *bars)),
                _ => None,
            })
            .collect();
        assert_eq!(spectra, [("strings", count)]);
    }
    let look = |config: Value| {
        let tile = frame("visualizer", [40., 12.], "normal", config);
        nodes(&tile)
            .into_iter()
            .find_map(|n| match &n.block {
                Block::Spectrum { look, .. } => Some(look.clone()),
                _ => None,
            })
            .expect("a spectrum")
    };
    assert!(look(json!({})).is_usual());
    let own = look(json!({"thickness":60,"tips":false,"segments":true,"tipSize":9_000}));
    assert_eq!(
        (own.thickness, own.tips, own.segments, own.tip_size),
        (60, false, true, 400)
    );
    assert!(own.echo && own.length == 100, "the rest stays as it was");
}

#[test]
fn caption_belongs_to_the_picture() {
    let picture = |caption: &str| {
        frame(
            "picture",
            [16., 20.],
            "normal",
            json!({"picture":"sample","caption":caption}),
        )
    };
    assert!(words(&picture("")).is_empty());
    let captioned = picture("Amber inlet");
    assert_eq!(words(&captioned), ["Amber inlet"]);
    let sample: WidgetFrame = serde_json::from_str(include_str!("golden/picture/caption.json")).expect("picture");
    assert_eq!(captioned, sample);
}

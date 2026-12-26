//! Reading a finished JSON tree into the frame types, as quietly as possible.

use au_contracts::home::{ArtProblem, ArtState, Fit};
use au_contracts::ids::{CoverId, TrackId};
use au_contracts::json::Problem;
use au_contracts::theme::Rgba;
use au_contracts::widget::{
    Align, Bind, Block, ButtonLook, ChartStyle, Color, Common, Enter, Justify, Live, Node, NumberValue, SpectrumLook,
    TextAlign, TextRole, TextValue, WidgetFrame,
};
use serde_json::{Map, Value};

use super::Limits;

pub(super) fn finish(tree: Value, limits: &Limits) -> (WidgetFrame, Vec<Problem>) {
    let mut builder = Builder {
        limits,
        count: 0,
        cut: false,
        problems: Vec::new(),
    };
    let root = builder.node(&tree, "root", 1).unwrap_or_default();
    (WidgetFrame { root, revision: 0 }, builder.problems)
}

struct Builder<'a> {
    limits: &'a Limits,
    count: usize,
    cut: bool,
    problems: Vec<Problem>,
}

impl Builder<'_> {
    fn problem(&mut self, path: &str, message: impl Into<String>) {
        self.problems.push(Problem {
            path: path.to_string(),
            message: message.into(),
        });
    }

    fn node(&mut self, value: &Value, path: &str, depth: usize) -> Option<Node> {
        if depth > self.limits.max_depth {
            if !self.cut {
                self.cut = true;
                self.problem(
                    path,
                    format!(
                        "blocks cannot be nested deeper than {} levels; the rest was cut",
                        self.limits.max_depth
                    ),
                );
            }
            return None;
        }
        if self.count >= self.limits.max_blocks {
            if !self.cut {
                self.cut = true;
                self.problem(
                    path,
                    format!(
                        "a frame holds at most {} blocks; the rest was cut",
                        self.limits.max_blocks
                    ),
                );
            }
            return None;
        }
        self.count += 1;
        let Some(obj) = value.as_object() else {
            self.problem(path, "a block must be a JSON object; drawn as empty space");
            return Some(Node {
                block: Block::Space,
                common: Common::default(),
            });
        };
        let kind = obj.get("kind").and_then(Value::as_str).unwrap_or("");
        let common = self.common(obj);
        let block = match kind {
            "column" => Block::Column {
                gap: number(obj, "gap", 0.0),
                align: align(text(obj, "align"), Align::Start),
                justify: justify(text(obj, "justify"), Justify::Start),
                children: self.children(obj, path, depth),
            },
            "row" => Block::Row {
                gap: number(obj, "gap", 0.0),
                align: align(text(obj, "align"), Align::Start),
                justify: justify(text(obj, "justify"), Justify::Start),
                children: self.children(obj, path, depth),
            },
            "stack" => Block::Stack {
                children: self.children(obj, path, depth),
            },
            "grid" => Block::Grid {
                columns: unsigned(obj, "columns", 2).clamp(1, 16) as u8,
                gap: number(obj, "gap", 0.0),
                children: self.children(obj, path, depth),
            },
            "scroll" => Block::Scroll {
                children: self.children(obj, path, depth),
            },
            "carousel" => Block::Carousel {
                every_s: number(obj, "everyS", 6.0).clamp(0.0, 3600.0),
                children: self.children(obj, path, depth),
            },
            "text" => Block::Text {
                value: self.text_value(obj.get("value")),
                role: role(text(obj, "role"), TextRole::Body),
                color: color(text(obj, "color"), "ink"),
                align: text_align(text(obj, "align"), TextAlign::Start),
                lines: unsigned(obj, "lines", 0).min(255) as u8,
                scale: number(obj, "scale", 1.0).clamp(0.05, 20.0),
            },
            "cover" => Block::Cover {
                of: obj.get("of").and_then(cover_id),
                size: number(obj, "size", 4.0).clamp(0.0, 100.0),
            },
            "picture" => Block::Picture {
                art: art_state(obj.get("art")),
                fit: fit(text(obj, "fit"), Fit::Cover),
            },
            "icon" => Block::Icon {
                name: cut(text(obj, "name").unwrap_or(""), self.limits.max_text),
                size: number(obj, "size", 1.5).clamp(0.0, 100.0),
                color: color(text(obj, "color"), "ink"),
            },
            "emblem" => Block::Emblem {
                size: number(obj, "size", 6.0).clamp(0.0, 100.0),
            },
            "bar" => Block::Bar {
                value: number_value(obj.get("value"), 0.0, 0.0, 1.0),
                color: color(text(obj, "color"), "accent"),
                track: color(text(obj, "track"), "surfaceRaised"),
            },
            "ring" => Block::Ring {
                value: number_value(obj.get("value"), 0.0, 0.0, 1.0),
                size: number(obj, "size", 8.0).clamp(0.0, 100.0),
                width: number(obj, "width", 0.5).clamp(0.0, 100.0),
                color: color(text(obj, "color"), "accent"),
                track: color(text(obj, "track"), "surfaceRaised"),
                children: self.children(obj, path, depth),
            },
            "chart" => Block::Chart {
                values: self.chart_values(obj.get("values")),
                style: chart_style(text(obj, "style"), ChartStyle::Bars),
                color: color(text(obj, "color"), "accent"),
            },
            "stars" => Block::Stars {
                value: unsigned(obj, "value", 0).min(5) as u8,
                track: obj.get("track").and_then(track_id),
            },
            "spectrum" => Block::Spectrum {
                style: cut(text(obj, "style").unwrap_or("bars"), self.limits.max_text),
                bars: unsigned(obj, "bars", 32).clamp(1, 255) as u8,
                color: color(text(obj, "color"), "accent"),
                look: obj
                    .get("look")
                    .and_then(Value::as_object)
                    .map(spectrum_look)
                    .unwrap_or_default(),
            },
            "lyric" => Block::Lyric {
                lines: unsigned(obj, "lines", 1).clamp(1, 5) as u8,
                translation: boolean(obj, "translation", false),
                color: color(text(obj, "color"), "ink"),
            },
            "button" => Block::Button {
                icon: text(obj, "icon").map(|s| cut(s, self.limits.max_text)),
                text: text(obj, "text").map(|s| cut(s, self.limits.max_text)),
                look: button_look(text(obj, "look"), ButtonLook::Soft),
            },
            "slider" => Block::Slider {
                of: bind(obj.get("of"), Bind::Volume),
                color: color(text(obj, "color"), "accent"),
            },
            "toggle" => Block::Toggle {
                of: bind(obj.get("of"), Bind::Shuffle),
                icon: text(obj, "icon").map(|s| cut(s, self.limits.max_text)),
                color: color(text(obj, "color"), "accent"),
            },
            "space" => Block::Space,
            other => {
                let name = if other.is_empty() { "(missing)" } else { other };
                self.problem(path, format!("unknown block \"{name}\"; drawn as empty space"));
                Block::Space
            }
        };
        Some(Node { block, common })
    }

    fn children(&mut self, obj: &Map<String, Value>, path: &str, depth: usize) -> Vec<Node> {
        let Some(list) = obj.get("children").and_then(Value::as_array) else {
            return Vec::new();
        };
        let mut children = Vec::new();
        for (index, child) in list.iter().enumerate() {
            if self.count >= self.limits.max_blocks {
                let child_path = format!("{path}.children[{index}]");
                self.problem(
                    &child_path,
                    format!(
                        "a frame holds at most {} blocks; the rest was cut",
                        self.limits.max_blocks
                    ),
                );
                self.cut = true;
                break;
            }
            let child_path = format!("{path}.children[{index}]");
            if let Some(node) = self.node(child, &child_path, depth + 1) {
                children.push(node);
            }
        }
        children
    }

    fn common(&self, obj: &Map<String, Value>) -> Common {
        Common {
            press: text(obj, "press").map(str::to_string),
            hold: text(obj, "hold").map(str::to_string),
            grow: number(obj, "grow", 0.0).max(0.0),
            w: opt_number(obj, "w"),
            h: opt_number(obj, "h"),
            dx: number(obj, "dx", 0.0).clamp(-200.0, 200.0),
            dy: number(obj, "dy", 0.0).clamp(-200.0, 200.0),
            turn: number(obj, "turn", 0.0).clamp(-180.0, 180.0),
            lift: number(obj, "lift", 0.0).clamp(0.0, 20.0),
            pad: number(obj, "pad", 0.0),
            fill: text(obj, "fill").map(|text| color(Some(text), "ink")),
            round: number(obj, "round", 0.0).max(0.0),
            opacity: number(obj, "opacity", 1.0).clamp(0.0, 1.0),
            enter: enter(text(obj, "enter"), Enter::None),
            key: text(obj, "key")
                .map(|s| cut(s, self.limits.max_text.min(128)))
                .filter(|s| !s.is_empty()),
            pulse: number(obj, "pulse", 0.0).clamp(0.0, 1.0),
            label: text(obj, "label").map(|s| cut(s, self.limits.max_text)),
        }
    }

    fn text_value(&self, value: Option<&Value>) -> TextValue {
        let max = self.limits.max_text;
        match value {
            Some(Value::String(text)) => TextValue::Fixed(cut(text, max)),
            Some(Value::Object(fields)) => match fields.get("kind").and_then(Value::as_str) {
                Some("live") => match fields.get("value").and_then(Value::as_str).and_then(live) {
                    Some(live) => TextValue::Live(live),
                    None => TextValue::Fixed(String::new()),
                },
                _ => TextValue::Fixed(cut(fields.get("value").and_then(Value::as_str).unwrap_or(""), max)),
            },
            _ => TextValue::Fixed(String::new()),
        }
    }

    fn chart_values(&self, value: Option<&Value>) -> Vec<f32> {
        let Some(list) = value.and_then(Value::as_array) else {
            return Vec::new();
        };
        list.iter()
            .take(self.limits.max_list)
            .map(|v| finite(v.as_f64().unwrap_or(0.0) as f32, 0.0))
            .collect()
    }
}

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        text.chars().take(max).collect()
    }
}

fn text<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Value::as_str)
}

fn finite(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn number(obj: &Map<String, Value>, key: &str, fallback: f32) -> f32 {
    obj.get(key)
        .and_then(Value::as_f64)
        .map_or(fallback, |v| finite(v as f32, fallback))
}

fn opt_number(obj: &Map<String, Value>, key: &str) -> Option<f32> {
    obj.get(key).and_then(Value::as_f64).map(|v| finite(v as f32, 0.0))
}

fn unsigned(obj: &Map<String, Value>, key: &str, fallback: u64) -> u64 {
    match obj.get(key).and_then(Value::as_f64) {
        Some(v) if v.is_finite() => {
            if v <= 0.0 {
                0
            } else if v >= u64::MAX as f64 {
                u64::MAX
            } else {
                v as u64
            }
        }
        _ => fallback,
    }
}

fn boolean(obj: &Map<String, Value>, key: &str, fallback: bool) -> bool {
    obj.get(key).and_then(Value::as_bool).unwrap_or(fallback)
}

fn spectrum_look(obj: &Map<String, Value>) -> SpectrumLook {
    let usual = SpectrumLook::default();
    let size = |key: &str, usual: u16| u16::try_from(unsigned(obj, key, usual.into())).unwrap_or(u16::MAX);
    SpectrumLook {
        thickness: size("thickness", usual.thickness),
        length: size("length", usual.length),
        rounding: size("rounding", usual.rounding),
        segments: boolean(obj, "segments", usual.segments),
        tips: boolean(obj, "tips", usual.tips),
        tip_size: size("tipSize", usual.tip_size),
        echo: boolean(obj, "echo", usual.echo),
        hole: size("hole", usual.hole),
        flip: boolean(obj, "flip", usual.flip),
        centred: boolean(obj, "centred", usual.centred),
        fade: boolean(obj, "fade", usual.fade),
    }
    .clamped()
}

fn cover_id(value: &Value) -> Option<CoverId> {
    match value {
        Value::Number(n) => n.as_i64().map(CoverId),
        Value::String(s) => s.parse().ok().map(CoverId),
        _ => None,
    }
}

fn track_id(value: &Value) -> Option<TrackId> {
    match value {
        Value::Number(n) => n.as_i64().map(TrackId),
        Value::String(s) => s.parse().ok().map(TrackId),
        _ => None,
    }
}

fn live(name: &str) -> Option<Live> {
    Some(match name {
        "position" => Live::Position,
        "left" => Live::Left,
        "progress" => Live::Progress,
        "volume" => Live::Volume,
        "level" => Live::Level,
        "beat" => Live::Beat,
        "clock" => Live::Clock,
        "sleep" => Live::Sleep,
        _ => return None,
    })
}

fn number_value(value: Option<&Value>, fallback: f32, low: f32, high: f32) -> NumberValue {
    match value {
        Some(Value::Number(n)) => {
            NumberValue::Fixed(finite(n.as_f64().unwrap_or(0.0) as f32, fallback).clamp(low, high))
        }
        Some(Value::Object(fields)) => match fields.get("kind").and_then(Value::as_str) {
            Some("live") => match fields.get("value").and_then(Value::as_str).and_then(live) {
                Some(live) => NumberValue::Live(live),
                None => NumberValue::Fixed(fallback),
            },
            _ => {
                let n = fields.get("value").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                NumberValue::Fixed(finite(n, fallback).clamp(low, high))
            }
        },
        _ => NumberValue::Fixed(fallback),
    }
}

fn bind(value: Option<&Value>, fallback: Bind) -> Bind {
    match value {
        Some(Value::Object(fields)) => match fields.get("kind").and_then(Value::as_str) {
            Some("volume") => Bind::Volume,
            Some("position") => Bind::Position,
            Some("speed") => Bind::Speed,
            Some("pitch") => Bind::Pitch,
            Some("crossfade") => Bind::Crossfade,
            Some("shuffle") => Bind::Shuffle,
            Some("repeat") => Bind::Repeat,
            Some("liked") => Bind::Liked,
            Some("muted") => Bind::Muted,
            Some("eq") => Bind::Eq,
            Some("autoplay") => Bind::Autoplay,
            Some("ambient") => Bind::Ambient {
                sound: fields.get("sound").and_then(Value::as_str).unwrap_or("").to_string(),
            },
            _ => fallback,
        },
        Some(Value::String(name)) => {
            if let Some(sound) = name.strip_prefix("ambient:") {
                Bind::Ambient {
                    sound: sound.to_string(),
                }
            } else {
                bind_from_name(name).unwrap_or(fallback)
            }
        }
        _ => fallback,
    }
}

fn bind_from_name(name: &str) -> Option<Bind> {
    Some(match name {
        "volume" => Bind::Volume,
        "position" => Bind::Position,
        "speed" => Bind::Speed,
        "pitch" => Bind::Pitch,
        "crossfade" => Bind::Crossfade,
        "shuffle" => Bind::Shuffle,
        "repeat" => Bind::Repeat,
        "liked" => Bind::Liked,
        "muted" => Bind::Muted,
        "eq" => Bind::Eq,
        "autoplay" => Bind::Autoplay,
        _ => return None,
    })
}

fn art_state(value: Option<&Value>) -> ArtState {
    let Some(Value::Object(fields)) = value else {
        return ArtState::Loading {
            fallback: String::new(),
        };
    };
    match fields.get("kind").and_then(Value::as_str) {
        Some("ready") => ArtState::Ready {
            path: fields.get("path").and_then(Value::as_str).unwrap_or("").to_string(),
            width: fields.get("width").and_then(Value::as_u64).unwrap_or(0) as u32,
            height: fields.get("height").and_then(Value::as_u64).unwrap_or(0) as u32,
            moving: fields.get("moving").and_then(Value::as_bool).unwrap_or(false),
            page: fields.get("page").and_then(Value::as_str).map(str::to_string),
        },
        Some("fallback") => ArtState::Fallback {
            id: fields.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
            reason: match fields.get("reason").and_then(Value::as_str) {
                Some("offline") => ArtProblem::Offline,
                Some("notAnImage") => ArtProblem::NotAnImage,
                Some("tooLarge") => ArtProblem::TooLarge,
                Some("blocked") => ArtProblem::Blocked,
                _ => ArtProblem::NotFound,
            },
        },
        _ => ArtState::Loading {
            fallback: fields.get("fallback").and_then(Value::as_str).unwrap_or("").to_string(),
        },
    }
}

fn color(text: Option<&str>, fallback: &str) -> Color {
    match text {
        Some(name) if name.starts_with('#') => name
            .parse::<Rgba>()
            .map(Color::Fixed)
            .unwrap_or_else(|_| Color::Token(fallback.to_string())),
        Some(name) => Color::Token(name.to_string()),
        None => Color::Token(fallback.to_string()),
    }
}

fn role(text: Option<&str>, fallback: TextRole) -> TextRole {
    match text {
        Some("display") => TextRole::Display,
        Some("title") => TextRole::Title,
        Some("body") => TextRole::Body,
        Some("label") => TextRole::Label,
        Some("mono") => TextRole::Mono,
        Some("numeral") => TextRole::Numeral,
        _ => fallback,
    }
}

fn align(text: Option<&str>, fallback: Align) -> Align {
    match text {
        Some("start") => Align::Start,
        Some("center") => Align::Center,
        Some("end") => Align::End,
        Some("stretch") => Align::Stretch,
        _ => fallback,
    }
}

fn justify(text: Option<&str>, fallback: Justify) -> Justify {
    match text {
        Some("start") => Justify::Start,
        Some("center") => Justify::Center,
        Some("end") => Justify::End,
        Some("between") => Justify::Between,
        _ => fallback,
    }
}

fn text_align(text: Option<&str>, fallback: TextAlign) -> TextAlign {
    match text {
        Some("start") => TextAlign::Start,
        Some("center") => TextAlign::Center,
        Some("end") => TextAlign::End,
        _ => fallback,
    }
}

fn enter(text: Option<&str>, fallback: Enter) -> Enter {
    match text {
        Some("none") => Enter::None,
        Some("fade") => Enter::Fade,
        Some("slide") => Enter::Slide,
        Some("type") => Enter::Type,
        _ => fallback,
    }
}

fn chart_style(text: Option<&str>, fallback: ChartStyle) -> ChartStyle {
    match text {
        Some("bars") => ChartStyle::Bars,
        Some("line") => ChartStyle::Line,
        Some("heat") => ChartStyle::Heat,
        _ => fallback,
    }
}

fn button_look(text: Option<&str>, fallback: ButtonLook) -> ButtonLook {
    match text {
        Some("filled") => ButtonLook::Filled,
        Some("soft") => ButtonLook::Soft,
        Some("plain") => ButtonLook::Plain,
        _ => fallback,
    }
}

fn fit(text: Option<&str>, fallback: Fit) -> Fit {
    match text {
        Some("cover") => Fit::Cover,
        Some("contain") => Fit::Contain,
        _ => fallback,
    }
}

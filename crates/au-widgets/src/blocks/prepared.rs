//! A manifest compiled once: every string is parsed already, every field has its type and default.

use au_contracts::home::{Fit, Size};
use au_contracts::json::Problem;
use au_contracts::theme::Rgba;
use au_contracts::widget::{Align, Bind, ButtonLook, ChartStyle, Enter, Justify, Live, TextAlign, TextRole};
use serde_json::{Map, Value};

use super::check::KNOWN_ACTIONS;
use super::expr::{Condition, Scope, Template};
use super::values::Values;
use crate::frame::Limits;

/// A parsed widget manifest. Make it once, then call [`evaluate`](Self::evaluate) on every change.
#[derive(Clone, Debug)]
pub struct Prepared {
    pub(crate) views: Vec<ViewDef>,
}

impl Prepared {
    /// Compiles `view` or `views` and `data` of a manifest. Never fails; bad parts have calm defaults and are named
    /// by [`check`](super::check).
    pub fn new(manifest: &Value) -> Self {
        let mut views = Vec::new();
        if let Some(list) = manifest.get("views").and_then(Value::as_array) {
            for version in list.iter().take(16) {
                let base = format!("views[{}]", views.len());
                let from = version.get("from").and_then(parse_from);
                let null = Value::Null;
                let view = version.get("view").unwrap_or(&null);
                let (root, problems) = compile_root(view, &format!("{base}.view"));
                views.push(ViewDef { from, root, problems });
            }
        } else if let Some(view) = manifest.get("view") {
            let (root, problems) = compile_root(view, "view");
            views.push(ViewDef {
                from: None,
                root,
                problems,
            });
        }
        Self { views }
    }

    /// Evaluates the version that fits `size` and returns the finished tree as JSON, ready for
    /// [`crate::frame::finish`], together with what was cut or unknown.
    pub fn evaluate(&self, values: &Values, size: Size) -> (Value, Vec<Problem>) {
        super::eval::evaluate(self, values, size)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ViewDef {
    pub(crate) from: Option<(f32, f32)>,
    pub(crate) root: BlockDef,
    pub(crate) problems: Vec<Problem>,
}

#[derive(Clone, Debug)]
pub(crate) struct BlockDef {
    pub(crate) path: String,
    pub(crate) common: CommonDef,
    pub(crate) kind: BlockKind,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CommonDef {
    pub(crate) condition: Option<Condition>,
    pub(crate) press: Option<ActionDef>,
    pub(crate) hold: Option<ActionDef>,
    pub(crate) grow: f32,
    pub(crate) w: Option<Amount>,
    pub(crate) h: Option<Amount>,
    pub(crate) dx: Option<Amount>,
    pub(crate) dy: Option<Amount>,
    pub(crate) turn: Option<Amount>,
    pub(crate) lift: f32,
    pub(crate) pad: f32,
    pub(crate) fill: Option<String>,
    pub(crate) round: f32,
    pub(crate) opacity: Option<Amount>,
    pub(crate) enter: Enter,
    pub(crate) key: Option<Template>,
    pub(crate) pulse: f32,
    pub(crate) label: Option<Template>,
}

/// A number that is written down, or one that comes from the data.
#[derive(Clone, Debug)]
pub(crate) enum Amount {
    Fixed(f32),
    From(Template),
}

impl Amount {
    fn read(fields: &Map<String, Value>, key: &str) -> Option<Self> {
        match fields.get(key)? {
            Value::String(text) => Template::parse(text).ok().map(Self::From),
            value => value
                .as_f64()
                .map(|n| n as f32)
                .filter(|n| n.is_finite())
                .map(Self::Fixed),
        }
    }

    pub(crate) fn eval(&self, scope: &Scope<'_, '_>) -> Option<f32> {
        match self {
            Self::Fixed(number) => Some(*number),
            Self::From(template) => template
                .eval(scope)
                .as_f64()
                .map(|n| n as f32)
                .filter(|n| n.is_finite()),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum ActionDef {
    Name(String),
    Full { name: String, args: ArgDef },
}

#[derive(Clone, Debug)]
pub(crate) enum ArgDef {
    Static(Value),
    Template(Template),
    Array(Vec<ArgDef>),
    Object(Vec<(String, ArgDef)>),
}

#[derive(Clone, Debug)]
pub(crate) enum BlockKind {
    Column {
        gap: f32,
        align: Align,
        justify: Justify,
        children: Vec<BlockDef>,
    },
    Row {
        gap: f32,
        align: Align,
        justify: Justify,
        children: Vec<BlockDef>,
    },
    Stack {
        children: Vec<BlockDef>,
    },
    Grid {
        columns: u8,
        gap: f32,
        children: Vec<BlockDef>,
    },
    Scroll {
        children: Vec<BlockDef>,
    },
    Carousel {
        every: f32,
        children: Vec<BlockDef>,
    },
    Each {
        list: Template,
        max: Option<usize>,
        show: Option<Box<BlockDef>>,
        empty: Option<Box<BlockDef>>,
    },
    Text {
        value: Template,
        role: TextRole,
        color: String,
        align: TextAlign,
        lines: u8,
        scale: f32,
    },
    Cover {
        of: Option<Template>,
        size: f32,
    },
    Picture {
        art: Template,
        fit: Fit,
    },
    Icon {
        name: Template,
        size: f32,
        color: String,
    },
    Emblem {
        size: f32,
    },
    Bar {
        value: ValueDef,
        color: String,
        track: String,
    },
    Ring {
        value: ValueDef,
        size: f32,
        width: f32,
        color: String,
        track: String,
        children: Vec<BlockDef>,
    },
    Chart {
        values: ChartDef,
        style: ChartStyle,
        color: String,
    },
    Stars {
        value: ValueDef,
        track: Option<Template>,
    },
    Spectrum {
        style: Template,
        bars: ArgDef,
        color: String,
        look: Option<ArgDef>,
    },
    Lyric {
        lines: u8,
        translation: bool,
        color: String,
    },
    Button {
        icon: Option<Template>,
        text: Option<Template>,
        look: ButtonLook,
    },
    Slider {
        of: Bind,
        color: String,
    },
    Toggle {
        of: Bind,
        icon: Option<Template>,
        color: String,
    },
    Space,
    Unknown {
        kind: String,
    },
}

#[derive(Clone, Debug)]
pub(crate) enum ValueDef {
    Live(Live),
    Number(f32),
    Template(Template),
}

#[derive(Clone, Debug)]
pub(crate) enum ChartDef {
    Numbers(Vec<f32>),
    Template(Template),
}

fn parse_from(value: &Value) -> Option<(f32, f32)> {
    let pair = value.as_array().filter(|pair| pair.len() == 2)?;
    let w = pair.first()?.as_f64()?;
    let h = pair.get(1)?.as_f64()?;
    (w.is_finite() && h.is_finite() && w >= 0.0 && h >= 0.0).then_some((w as f32, h as f32))
}

fn compile_root(root: &Value, path: &str) -> (BlockDef, Vec<Problem>) {
    let mut ctx = Compile {
        limits: Limits::default(),
        problems: Vec::new(),
        count: 0,
        cut_depth: false,
        cut_blocks: false,
    };
    let block = ctx.block(root, path, 1, false);
    let root = block.unwrap_or_else(|| BlockDef {
        path: path.to_string(),
        common: CommonDef::default(),
        kind: BlockKind::Space,
    });
    (root, ctx.problems)
}

struct Compile {
    limits: Limits,
    problems: Vec<Problem>,
    count: usize,
    cut_depth: bool,
    cut_blocks: bool,
}

impl Compile {
    fn problem(&mut self, path: &str, message: impl Into<String>) {
        if self.problems.len() < 100 {
            self.problems.push(Problem {
                path: path.to_string(),
                message: message.into(),
            });
        }
    }

    fn block(&mut self, value: &Value, path: &str, depth: usize, child: bool) -> Option<BlockDef> {
        if depth > self.limits.max_depth {
            if !self.cut_depth {
                self.cut_depth = true;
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
            if !self.cut_blocks {
                self.cut_blocks = true;
                self.problem(
                    path,
                    format!(
                        "a frame holds at most {} blocks; the rest was cut",
                        self.limits.max_blocks
                    ),
                );
            }
            return if child { None } else { Some(self.space(path)) };
        }
        let Some(fields) = value.as_object() else {
            return if child { None } else { Some(self.space(path)) };
        };
        self.count += 1;
        let kind = fields.get("kind").and_then(Value::as_str).unwrap_or("");
        let common = compile_common(fields);
        let block_kind = match kind {
            "column" | "row" => {
                let gap = number(fields, "gap", 0.0);
                let align = align(text(fields, "align"));
                let justify = justify(text(fields, "justify"));
                let children = self.children(fields, path, depth);
                if kind == "column" {
                    BlockKind::Column {
                        gap,
                        align,
                        justify,
                        children,
                    }
                } else {
                    BlockKind::Row {
                        gap,
                        align,
                        justify,
                        children,
                    }
                }
            }
            "stack" => BlockKind::Stack {
                children: self.children(fields, path, depth),
            },
            "grid" => BlockKind::Grid {
                columns: integer(fields, "columns", 2).clamp(1, 16) as u8,
                gap: number(fields, "gap", 0.0),
                children: self.children(fields, path, depth),
            },
            "scroll" => BlockKind::Scroll {
                children: self.children(fields, path, depth),
            },
            "carousel" => BlockKind::Carousel {
                every: positive(fields, "every", 6.0).clamp(0.01, 3600.0),
                children: self.children(fields, path, depth),
            },
            "each" => {
                let list = template_field(fields, "in");
                let max = fields
                    .get("max")
                    .and_then(Value::as_f64)
                    .filter(|n| n.is_finite() && (1.0..=50.0).contains(n))
                    .map(|n| n as usize);
                let show = fields
                    .get("show")
                    .and_then(|show| self.block(show, &format!("{path}.show"), depth + 1, true))
                    .map(Box::new);
                let empty = fields
                    .get("empty")
                    .and_then(|empty| self.block(empty, &format!("{path}.empty"), depth + 1, true))
                    .map(Box::new);
                BlockKind::Each { list, max, show, empty }
            }
            "text" => BlockKind::Text {
                value: template_field(fields, "value"),
                role: role(text(fields, "role")),
                color: color(text(fields, "color"), "ink"),
                align: text_align(text(fields, "align")),
                lines: integer(fields, "lines", 0).clamp(0, 255) as u8,
                scale: positive(fields, "scale", 1.0).clamp(0.05, 20.0),
            },
            "cover" => BlockKind::Cover {
                of: fields.get("of").map(template_value),
                size: positive(fields, "size", 4.0).clamp(0.0, 100.0),
            },
            "picture" => BlockKind::Picture {
                art: template_field(fields, "art"),
                fit: fit(text(fields, "fit")),
            },
            "icon" => BlockKind::Icon {
                name: template_field(fields, "name"),
                size: positive(fields, "size", 1.5).clamp(0.0, 100.0),
                color: color(text(fields, "color"), "ink"),
            },
            "emblem" => BlockKind::Emblem {
                size: positive(fields, "size", 6.0).clamp(0.0, 100.0),
            },
            "bar" => BlockKind::Bar {
                value: value_def(fields.get("value"), 0.0, 0.0, 1.0),
                color: color(text(fields, "color"), "accent"),
                track: color(text(fields, "track"), "surfaceRaised"),
            },
            "ring" => BlockKind::Ring {
                value: value_def(fields.get("value"), 0.0, 0.0, 1.0),
                size: positive(fields, "size", 8.0).clamp(0.0, 100.0),
                width: positive(fields, "width", 0.5).clamp(0.0, 100.0),
                color: color(text(fields, "color"), "accent"),
                track: color(text(fields, "track"), "surfaceRaised"),
                children: self.children(fields, path, depth),
            },
            "chart" => BlockKind::Chart {
                values: match fields.get("values") {
                    Some(Value::Array(list)) => ChartDef::Numbers(
                        list.iter()
                            .take(self.limits.max_list)
                            .map(|value| scalar_f32(value, 0.0))
                            .collect(),
                    ),
                    Some(value) => ChartDef::Template(template_value(value)),
                    None => ChartDef::Numbers(Vec::new()),
                },
                style: chart_style(text(fields, "style")),
                color: color(text(fields, "color"), "accent"),
            },
            "stars" => BlockKind::Stars {
                value: value_def(fields.get("value"), 0.0, 0.0, 5.0),
                track: fields.get("track").map(template_value),
            },
            "spectrum" => BlockKind::Spectrum {
                style: template_field(fields, "style"),
                bars: fields
                    .get("bars")
                    .map_or(ArgDef::Static(Value::from(32)), |bars| compile_arg(bars, 0)),
                color: color(text(fields, "color"), "accent"),
                look: fields.get("look").map(|look| compile_arg(look, 0)),
            },
            "lyric" => BlockKind::Lyric {
                lines: integer(fields, "lines", 1).clamp(1, 5) as u8,
                translation: fields.get("translation").and_then(Value::as_bool).unwrap_or(false),
                color: color(text(fields, "color"), "ink"),
            },
            "button" => BlockKind::Button {
                icon: fields.get("icon").map(template_value),
                text: fields.get("text").map(template_value),
                look: button_look(text(fields, "look")),
            },
            "slider" => BlockKind::Slider {
                of: bind(text(fields, "of"), Bind::Volume),
                color: color(text(fields, "color"), "accent"),
            },
            "toggle" => BlockKind::Toggle {
                of: bind(text(fields, "of"), Bind::Shuffle),
                icon: fields.get("icon").map(template_value),
                color: color(text(fields, "color"), "accent"),
            },
            "space" => BlockKind::Space,
            other => BlockKind::Unknown {
                kind: if other.is_empty() {
                    "(missing)".to_string()
                } else {
                    other.to_string()
                },
            },
        };
        Some(BlockDef {
            path: path.to_string(),
            common,
            kind: block_kind,
        })
    }

    fn children(&mut self, fields: &Map<String, Value>, path: &str, depth: usize) -> Vec<BlockDef> {
        let Some(list) = fields.get("children").and_then(Value::as_array) else {
            return Vec::new();
        };
        let mut children = Vec::new();
        for (index, child) in list.iter().enumerate() {
            let child_path = format!("{path}.children[{index}]");
            if self.count >= self.limits.max_blocks {
                if !self.cut_blocks {
                    self.cut_blocks = true;
                    self.problem(
                        &child_path,
                        format!(
                            "a frame holds at most {} blocks; the rest was cut",
                            self.limits.max_blocks
                        ),
                    );
                }
                break;
            }
            if let Some(block) = self.block(child, &child_path, depth + 1, true) {
                children.push(block);
            }
        }
        children
    }

    fn space(&self, path: &str) -> BlockDef {
        BlockDef {
            path: path.to_string(),
            common: CommonDef::default(),
            kind: BlockKind::Space,
        }
    }
}

fn compile_common(fields: &Map<String, Value>) -> CommonDef {
    let condition = fields
        .get("if")
        .and_then(Value::as_str)
        .and_then(|text| Condition::parse(text).ok());
    let press = fields.get("press").and_then(compile_action);
    let hold = fields.get("hold").and_then(compile_action);
    CommonDef {
        condition,
        press,
        hold,
        grow: number(fields, "grow", 0.0).max(0.0),
        w: Amount::read(fields, "w"),
        h: Amount::read(fields, "h"),
        dx: Amount::read(fields, "dx"),
        dy: Amount::read(fields, "dy"),
        turn: Amount::read(fields, "turn"),
        lift: number(fields, "lift", 0.0).max(0.0),
        pad: number(fields, "pad", 0.0),
        fill: text(fields, "fill").map(|value| color(Some(value), "ink")),
        round: number(fields, "round", 0.0).max(0.0),
        opacity: Amount::read(fields, "opacity"),
        enter: enter(text(fields, "enter")),
        key: fields.get("key").map(template_value),
        pulse: number(fields, "pulse", 0.0).clamp(0.0, 1.0),
        label: fields.get("label").map(template_value),
    }
}

fn compile_action(value: &Value) -> Option<ActionDef> {
    match value {
        Value::String(name) if !name.is_empty() => Some(ActionDef::Name(name.to_string())),
        Value::String(_) => None,
        Value::Object(fields) => {
            let name = fields.get("name").and_then(Value::as_str)?.to_string();
            if name.is_empty() {
                return None;
            }
            let args = match fields.get("args") {
                Some(args) => compile_arg(args, 0),
                None => ArgDef::Static(Value::Object(Map::new())),
            };
            Some(ActionDef::Full { name, args })
        }
        _ => None,
    }
}

fn compile_arg(value: &Value, depth: usize) -> ArgDef {
    if depth > 32 {
        return ArgDef::Static(Value::Null);
    }
    match value {
        Value::String(text) => ArgDef::Template(Template::parse(text).unwrap_or_else(|_| Template::empty())),
        Value::Array(list) => ArgDef::Array(list.iter().take(300).map(|item| compile_arg(item, depth + 1)).collect()),
        Value::Object(fields) => ArgDef::Object(
            fields
                .iter()
                .take(300)
                .map(|(key, value)| (key.to_string(), compile_arg(value, depth + 1)))
                .collect(),
        ),
        other => ArgDef::Static(Value::clone(other)),
    }
}

fn template_value(value: &Value) -> Template {
    match value {
        Value::String(text) => Template::parse(text).unwrap_or_else(|_| Template::empty()),
        Value::Number(number) => {
            let mut text = String::new();
            super::expr::push_json_number(&mut text, number);
            Template::literal(text)
        }
        Value::Bool(flag) => Template::literal((if *flag { "true" } else { "false" }).to_string()),
        _ => Template::empty(),
    }
}

fn template_field(fields: &Map<String, Value>, key: &str) -> Template {
    fields.get(key).map(template_value).unwrap_or_else(Template::empty)
}

fn value_def(value: Option<&Value>, fallback: f32, low: f32, high: f32) -> ValueDef {
    match value {
        Some(number @ Value::Number(_)) => ValueDef::Number(scalar_f32(number, fallback).clamp(low, high)),
        Some(Value::String(text)) => {
            let template = Template::parse(text).unwrap_or_else(|_| Template::empty());
            match template.live() {
                Some(live) => ValueDef::Live(live),
                None => ValueDef::Template(template),
            }
        }
        Some(other) => ValueDef::Template(template_value(other)),
        None => ValueDef::Number(fallback),
    }
}

fn scalar_f32(value: &Value, fallback: f32) -> f32 {
    value
        .as_f64()
        .map(|n| {
            let f = n as f32;
            if f.is_finite() { f } else { fallback }
        })
        .unwrap_or(fallback)
}

fn text<'a>(fields: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    fields.get(key).and_then(Value::as_str)
}

fn number(fields: &Map<String, Value>, key: &str, fallback: f32) -> f32 {
    fields
        .get(key)
        .and_then(Value::as_f64)
        .map(|n| {
            let f = n as f32;
            if f.is_finite() { f } else { fallback }
        })
        .unwrap_or(fallback)
}

fn positive(fields: &Map<String, Value>, key: &str, fallback: f32) -> f32 {
    number(fields, key, fallback)
}

fn integer(fields: &Map<String, Value>, key: &str, fallback: u64) -> u64 {
    match fields.get(key).and_then(Value::as_f64) {
        Some(n) if n.is_finite() => {
            if n <= 0.0 {
                0
            } else if n >= u64::MAX as f64 {
                u64::MAX
            } else {
                n as u64
            }
        }
        _ => fallback,
    }
}

fn color(text: Option<&str>, fallback: &str) -> String {
    match text {
        Some(name) if name.starts_with('#') => name
            .parse::<Rgba>()
            .map(|rgba| rgba.to_string())
            .unwrap_or_else(|_| fallback.to_string()),
        Some(name) if !name.is_empty() => name.to_string(),
        _ => fallback.to_string(),
    }
}

fn role(text: Option<&str>) -> TextRole {
    match text {
        Some("display") => TextRole::Display,
        Some("title") => TextRole::Title,
        Some("label") => TextRole::Label,
        Some("mono") => TextRole::Mono,
        Some("numeral") => TextRole::Numeral,
        _ => TextRole::Body,
    }
}

fn align(text: Option<&str>) -> Align {
    match text {
        Some("center") => Align::Center,
        Some("end") => Align::End,
        Some("stretch") => Align::Stretch,
        _ => Align::Start,
    }
}

fn justify(text: Option<&str>) -> Justify {
    match text {
        Some("center") => Justify::Center,
        Some("end") => Justify::End,
        Some("between") => Justify::Between,
        _ => Justify::Start,
    }
}

fn text_align(text: Option<&str>) -> TextAlign {
    match text {
        Some("center") => TextAlign::Center,
        Some("end") => TextAlign::End,
        _ => TextAlign::Start,
    }
}

fn enter(text: Option<&str>) -> Enter {
    match text {
        Some("fade") => Enter::Fade,
        Some("slide") => Enter::Slide,
        Some("type") => Enter::Type,
        _ => Enter::None,
    }
}

fn chart_style(text: Option<&str>) -> ChartStyle {
    match text {
        Some("line") => ChartStyle::Line,
        Some("heat") => ChartStyle::Heat,
        _ => ChartStyle::Bars,
    }
}

fn button_look(text: Option<&str>) -> ButtonLook {
    match text {
        Some("filled") => ButtonLook::Filled,
        Some("plain") => ButtonLook::Plain,
        _ => ButtonLook::Soft,
    }
}

fn fit(text: Option<&str>) -> Fit {
    match text {
        Some("contain") => Fit::Contain,
        _ => Fit::Cover,
    }
}

fn bind(text: Option<&str>, fallback: Bind) -> Bind {
    let Some(name) = text else {
        return fallback;
    };
    if let Some(sound) = name.strip_prefix("ambient:") {
        return Bind::Ambient {
            sound: sound.to_string(),
        };
    }
    match name {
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
        _ => fallback,
    }
}

/// Decodes a press id made by a block widget back into the action it stands for.
///
/// A block without arguments keeps its name (`playback.toggle`). One with arguments is the compact JSON of
/// `{ "name": "...", "args": { ... } }`. Scripts choose their own ids and handle them in `onPress`.
pub fn press_action(id: &str) -> Option<au_contracts::home::Action> {
    if !id.starts_with('{') {
        if id.is_empty() || !KNOWN_ACTIONS.contains(&id) {
            return None;
        }
        return Some(au_contracts::home::Action::new(id));
    }
    let value: Value = serde_json::from_str(id).ok()?;
    let fields = value.as_object()?;
    let name = fields.get("name")?.as_str()?.to_string();
    if !KNOWN_ACTIONS.contains(&name.as_str()) {
        return None;
    }
    let args = match fields.get("args") {
        Some(args) => Value::clone(args),
        None => Value::Object(Map::new()),
    };
    Some(au_contracts::home::Action {
        name,
        args,
        grants: None,
    })
}

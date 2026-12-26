//! Evaluating a prepared widget with values into a finished tree of JSON blocks.

use au_contracts::home::{Fit, Size};
use au_contracts::json::Problem;
use au_contracts::widget::{Align, Bind, ButtonLook, ChartStyle, Enter, Justify, Live, TextAlign, TextRole};
use serde_json::{Map, Value};

use super::expr::{Local, Resolved, Scope, Template};
use super::prepared::{ActionDef, ArgDef, BlockDef, BlockKind, ChartDef, Prepared, ValueDef, ViewDef};
use super::values::Values;
use crate::frame::Limits;

pub(crate) fn evaluate(prepared: &Prepared, values: &Values, size: Size) -> (Value, Vec<Problem>) {
    let Some(view) = view_for(prepared, size) else {
        return (space(), Vec::new());
    };
    let mut evaluate = Evaluate {
        values,
        size,
        limits: Limits::default(),
        problems: view.problems.clone(),
        count: 0,
        cut_depth: false,
        cut_blocks: false,
    };
    let mut nodes = Vec::new();
    evaluate.nodes(std::slice::from_ref(&view.root), &[], 1, &mut nodes);
    let root = match nodes.len() {
        0 => space(),
        1 => nodes.remove(0),
        _ => {
            let mut map = Map::new();
            map.insert("kind".to_string(), Value::String("stack".to_string()));
            map.insert("children".to_string(), Value::Array(nodes));
            Value::Object(map)
        }
    };
    (root, evaluate.problems)
}

fn view_for(prepared: &Prepared, size: Size) -> Option<&ViewDef> {
    for view in &prepared.views {
        let fits = view.from.is_none_or(|(w, h)| size.w >= w && size.h >= h);
        if fits {
            return Some(view);
        }
    }
    prepared.views.last()
}

fn space() -> Value {
    let mut map = Map::new();
    map.insert("kind".to_string(), Value::String("space".to_string()));
    Value::Object(map)
}

struct Evaluate<'a> {
    values: &'a Values,
    size: Size,
    limits: Limits,
    problems: Vec<Problem>,
    count: usize,
    cut_depth: bool,
    cut_blocks: bool,
}

impl<'a> Evaluate<'a> {
    fn problem(&mut self, path: &str, message: impl Into<String>) {
        if self.problems.len() < 100 {
            self.problems.push(Problem {
                path: path.to_string(),
                message: message.into(),
            });
        }
    }

    fn block(&mut self, def: &BlockDef, locals: &[Local<'a>], depth: usize) -> Option<Value> {
        let values = self.values;
        let size = self.size;
        if let Some(condition) = &def.common.condition {
            let scope = Scope::new(values, locals, size);
            if !condition.test(&scope) {
                return None;
            }
        }
        if depth > self.limits.max_depth {
            if !self.cut_depth {
                self.cut_depth = true;
                self.problem(
                    &def.path,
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
                    &def.path,
                    format!(
                        "a frame holds at most {} blocks; the rest was cut",
                        self.limits.max_blocks
                    ),
                );
            }
            return None;
        }
        self.count += 1;
        let scope = Scope::new(values, locals, size);
        let mut map = Map::new();
        match &def.kind {
            BlockKind::Column {
                gap,
                align,
                justify,
                children,
            } => {
                map.insert("kind".to_string(), Value::String("column".to_string()));
                map.insert("gap".to_string(), f32_value(*gap));
                map.insert("align".to_string(), Value::String(align_name(*align).to_string()));
                map.insert("justify".to_string(), Value::String(justify_name(*justify).to_string()));
                let children = self.children(children, locals, depth);
                map.insert("children".to_string(), Value::Array(children));
            }
            BlockKind::Row {
                gap,
                align,
                justify,
                children,
            } => {
                map.insert("kind".to_string(), Value::String("row".to_string()));
                map.insert("gap".to_string(), f32_value(*gap));
                map.insert("align".to_string(), Value::String(align_name(*align).to_string()));
                map.insert("justify".to_string(), Value::String(justify_name(*justify).to_string()));
                let children = self.children(children, locals, depth);
                map.insert("children".to_string(), Value::Array(children));
            }
            BlockKind::Stack { children } => {
                map.insert("kind".to_string(), Value::String("stack".to_string()));
                let children = self.children(children, locals, depth);
                map.insert("children".to_string(), Value::Array(children));
            }
            BlockKind::Grid { columns, gap, children } => {
                map.insert("kind".to_string(), Value::String("grid".to_string()));
                map.insert("columns".to_string(), Value::from(*columns));
                map.insert("gap".to_string(), f32_value(*gap));
                let children = self.children(children, locals, depth);
                map.insert("children".to_string(), Value::Array(children));
            }
            BlockKind::Scroll { children } => {
                map.insert("kind".to_string(), Value::String("scroll".to_string()));
                let children = self.children(children, locals, depth);
                map.insert("children".to_string(), Value::Array(children));
            }
            BlockKind::Carousel { every, children } => {
                map.insert("kind".to_string(), Value::String("carousel".to_string()));
                map.insert("everyS".to_string(), f32_value(*every));
                let children = self.children(children, locals, depth);
                map.insert("children".to_string(), Value::Array(children));
            }
            BlockKind::Each { .. } => {
                let mut children = Vec::new();
                self.expand_each(def, locals, depth, &mut children);
                map.insert("kind".to_string(), Value::String("stack".to_string()));
                map.insert("children".to_string(), Value::Array(children));
            }
            BlockKind::Text {
                value,
                role,
                color,
                align,
                lines,
                scale,
            } => {
                map.insert("kind".to_string(), Value::String("text".to_string()));
                let text_value = match value.live() {
                    Some(live) => live_value(live),
                    None => fixed_text(value.eval(&scope).display_limited(self.limits.max_text)),
                };
                map.insert("value".to_string(), text_value);
                map.insert("role".to_string(), Value::String(role_name(*role).to_string()));
                map.insert("color".to_string(), tint(color, &scope));
                map.insert("align".to_string(), Value::String(text_align_name(*align).to_string()));
                map.insert("lines".to_string(), Value::from(*lines));
                map.insert("scale".to_string(), f32_value(*scale));
            }
            BlockKind::Cover { of, size } => {
                map.insert("kind".to_string(), Value::String("cover".to_string()));
                let id = of
                    .as_ref()
                    .and_then(|template| template.eval(&scope).as_value().and_then(id_i64));
                map.insert("of".to_string(), id.map_or(Value::Null, |id| Value::Number(id.into())));
                map.insert("size".to_string(), f32_value(*size));
            }
            BlockKind::Picture { art, fit } => {
                map.insert("kind".to_string(), Value::String("picture".to_string()));
                let reference = art.eval(&scope).display_limited(self.limits.max_text);
                let state = match values.art(&reference) {
                    Some(state) => serde_json::to_value(state).unwrap_or_else(|_| loading_art(&reference)),
                    None => loading_art(&reference),
                };
                map.insert("art".to_string(), state);
                map.insert("fit".to_string(), Value::String(fit_name(*fit).to_string()));
            }
            BlockKind::Icon { name, size, color } => {
                map.insert("kind".to_string(), Value::String("icon".to_string()));
                map.insert(
                    "name".to_string(),
                    Value::String(name.eval(&scope).display_limited(self.limits.max_text)),
                );
                map.insert("size".to_string(), f32_value(*size));
                map.insert("color".to_string(), tint(color, &scope));
            }
            BlockKind::Emblem { size } => {
                map.insert("kind".to_string(), Value::String("emblem".to_string()));
                map.insert("size".to_string(), f32_value(*size));
            }
            BlockKind::Bar { value, color, track } => {
                map.insert("kind".to_string(), Value::String("bar".to_string()));
                map.insert("value".to_string(), number_value(value, &scope, &def.path));
                map.insert("color".to_string(), tint(color, &scope));
                map.insert("track".to_string(), tint(track, &scope));
            }
            BlockKind::Ring {
                value,
                size,
                width,
                color,
                track,
                children,
            } => {
                map.insert("kind".to_string(), Value::String("ring".to_string()));
                map.insert("value".to_string(), number_value(value, &scope, &def.path));
                map.insert("size".to_string(), f32_value(*size));
                map.insert("width".to_string(), f32_value(*width));
                map.insert("color".to_string(), tint(color, &scope));
                map.insert("track".to_string(), tint(track, &scope));
                let children = self.children(children, locals, depth);
                map.insert("children".to_string(), Value::Array(children));
            }
            BlockKind::Chart { values, style, color } => {
                map.insert("kind".to_string(), Value::String("chart".to_string()));
                map.insert("values".to_string(), self.chart_values(values, &scope));
                map.insert("style".to_string(), Value::String(chart_name(*style).to_string()));
                map.insert("color".to_string(), tint(color, &scope));
            }
            BlockKind::Stars { value, track } => {
                map.insert("kind".to_string(), Value::String("stars".to_string()));
                let stars = match value {
                    ValueDef::Number(number) => number.round().clamp(0.0, 5.0) as u8,
                    ValueDef::Template(template) => template
                        .eval(&scope)
                        .as_f64()
                        .filter(|n| n.is_finite())
                        .map_or(0, |n| n.round().clamp(0.0, 5.0) as u8),
                    ValueDef::Live(_) => 0,
                };
                map.insert("value".to_string(), Value::from(stars));
                let track = track
                    .as_ref()
                    .and_then(|template| template.eval(&scope).as_value().and_then(id_i64));
                map.insert(
                    "track".to_string(),
                    track.map_or(Value::Null, |track| Value::Number(track.into())),
                );
            }
            BlockKind::Spectrum {
                style,
                bars,
                color,
                look,
            } => {
                map.insert("kind".to_string(), Value::String("spectrum".to_string()));
                map.insert(
                    "style".to_string(),
                    Value::String(style.eval(&scope).display_limited(self.limits.max_text)),
                );
                map.insert("bars".to_string(), bars.eval(&scope));
                if let Some(look) = look {
                    map.insert("look".to_string(), look.eval(&scope));
                }
                map.insert("color".to_string(), tint(color, &scope));
            }
            BlockKind::Lyric {
                lines,
                translation,
                color,
            } => {
                map.insert("kind".to_string(), Value::String("lyric".to_string()));
                map.insert("lines".to_string(), Value::from(*lines));
                map.insert("translation".to_string(), Value::Bool(*translation));
                map.insert("color".to_string(), tint(color, &scope));
            }
            BlockKind::Button { icon, text, look } => {
                map.insert("kind".to_string(), Value::String("button".to_string()));
                map.insert(
                    "icon".to_string(),
                    optional_text(icon.as_ref(), &scope, self.limits.max_text),
                );
                map.insert(
                    "text".to_string(),
                    optional_text(text.as_ref(), &scope, self.limits.max_text),
                );
                map.insert("look".to_string(), Value::String(button_look_name(*look).to_string()));
            }
            BlockKind::Slider { of, color } => {
                map.insert("kind".to_string(), Value::String("slider".to_string()));
                map.insert("of".to_string(), bind_value(of));
                map.insert("color".to_string(), tint(color, &scope));
            }
            BlockKind::Toggle { of, icon, color } => {
                map.insert("kind".to_string(), Value::String("toggle".to_string()));
                map.insert("of".to_string(), bind_value(of));
                map.insert(
                    "icon".to_string(),
                    optional_text(icon.as_ref(), &scope, self.limits.max_text),
                );
                map.insert("color".to_string(), tint(color, &scope));
            }
            BlockKind::Space => {
                map.insert("kind".to_string(), Value::String("space".to_string()));
            }
            BlockKind::Unknown { kind } => {
                map.insert("kind".to_string(), Value::String("space".to_string()));
                self.problem(
                    &format!("{}.kind", def.path),
                    format!("unknown block \"{kind}\"; drawn as empty space"),
                );
            }
        }
        self.common(def, &scope, &mut map);
        Some(Value::Object(map))
    }

    fn visible(&self, def: &BlockDef, locals: &[Local<'a>]) -> bool {
        match &def.common.condition {
            Some(condition) => condition.test(&Scope::new(self.values, locals, self.size)),
            None => true,
        }
    }

    fn nodes(&mut self, defs: &[BlockDef], locals: &[Local<'a>], depth: usize, out: &mut Vec<Value>) {
        for child in defs {
            if self.count >= self.limits.max_blocks {
                if !self.cut_blocks {
                    self.cut_blocks = true;
                    self.problem(
                        &child.path,
                        format!(
                            "a frame holds at most {} blocks; the rest was cut",
                            self.limits.max_blocks
                        ),
                    );
                }
                break;
            }
            if matches!(&child.kind, BlockKind::Each { .. }) {
                self.expand_each(child, locals, depth, out);
            } else if let Some(node) = self.block(child, locals, depth) {
                out.push(node);
            }
        }
    }

    fn expand_each(&mut self, def: &BlockDef, locals: &[Local<'a>], depth: usize, out: &mut Vec<Value>) {
        let values = self.values;
        let size = self.size;
        if !self.visible(def, locals) {
            return;
        }
        if depth > self.limits.max_depth {
            if !self.cut_depth {
                self.cut_depth = true;
                self.problem(
                    &def.path,
                    format!(
                        "blocks cannot be nested deeper than {} levels; the rest was cut",
                        self.limits.max_depth
                    ),
                );
            }
            return;
        }
        let BlockKind::Each { list, max, show, empty } = &def.kind else {
            return;
        };
        let scope = Scope::new(values, locals, size);
        let items: &'a [Value] = match list.lone() {
            Some(slot) if slot.filters.is_empty() => match scope.resolve(&slot.path) {
                Resolved::Ref(Value::Array(items)) => items.as_slice(),
                _ => &[],
            },
            _ => &[],
        };
        let limit = self.limits.max_list;
        if max.is_none() && items.len() > limit {
            self.problem(
                &def.path,
                format!("a list shows at most {limit} entries; the rest was cut"),
            );
        }
        let take = items.len().min((*max).unwrap_or(usize::MAX)).min(limit);
        if take == 0 {
            if let Some(empty) = empty.as_deref() {
                self.nodes(std::slice::from_ref(empty), locals, depth + 1, out);
            }
            return;
        }
        let Some(show) = show.as_deref() else {
            return;
        };
        let mut child_locals = locals.to_vec();
        for index in 0..take {
            if self.count >= self.limits.max_blocks {
                if !self.cut_blocks {
                    self.cut_blocks = true;
                    self.problem(
                        &def.path,
                        format!(
                            "a frame holds at most {} blocks; the rest was cut",
                            self.limits.max_blocks
                        ),
                    );
                }
                break;
            }
            let Some(item) = items.get(index) else {
                break;
            };
            child_locals.push(Local {
                item,
                index: index as u64,
            });
            self.nodes(std::slice::from_ref(show), &child_locals, depth + 1, out);
            child_locals.pop();
        }
    }

    fn children(&mut self, defs: &[BlockDef], locals: &[Local<'a>], depth: usize) -> Vec<Value> {
        let mut out = Vec::new();
        self.nodes(defs, locals, depth + 1, &mut out);
        out
    }

    fn chart_values(&self, def: &ChartDef, scope: &Scope<'_, '_>) -> Value {
        match def {
            ChartDef::Numbers(numbers) => Value::Array(numbers.iter().map(|n| f32_value(*n)).collect()),
            ChartDef::Template(template) => {
                let resolved = template.eval(scope);
                let mut out = Vec::new();
                if let Some(Value::Array(list)) = resolved.as_value() {
                    for item in list.iter().take(self.limits.max_list) {
                        let number = item
                            .as_f64()
                            .filter(|n| n.is_finite())
                            .map(|n| {
                                let f = n as f32;
                                if f.is_finite() { f } else { 0.0 }
                            })
                            .unwrap_or(0.0);
                        out.push(f32_value(number));
                    }
                }
                Value::Array(out)
            }
        }
    }

    fn common(&mut self, def: &BlockDef, scope: &Scope<'_, '_>, map: &mut Map<String, Value>) {
        let common = &def.common;
        if let Some(action) = &common.press
            && let Some(id) = action_id(action, scope)
        {
            map.insert("press".to_string(), Value::String(id));
        }
        if let Some(action) = &common.hold
            && let Some(id) = action_id(action, scope)
        {
            map.insert("hold".to_string(), Value::String(id));
        }
        if common.grow != 0.0 {
            map.insert("grow".to_string(), f32_value(common.grow));
        }
        for (key, amount) in [("w", &common.w), ("h", &common.h)] {
            if let Some(size) = amount.as_ref().and_then(|a| a.eval(scope)).filter(|n| *n > 0.0) {
                map.insert(key.to_string(), f32_value(size));
            }
        }
        for (key, amount) in [("dx", &common.dx), ("dy", &common.dy), ("turn", &common.turn)] {
            if let Some(shift) = amount.as_ref().and_then(|a| a.eval(scope)).filter(|n| *n != 0.0) {
                map.insert(key.to_string(), f32_value(shift));
            }
        }
        if common.lift != 0.0 {
            map.insert("lift".to_string(), f32_value(common.lift));
        }
        if common.pad != 0.0 {
            map.insert("pad".to_string(), f32_value(common.pad));
        }
        if let Some(fill) = &common.fill {
            map.insert("fill".to_string(), tint(fill, scope));
        }
        if common.round != 0.0 {
            map.insert("round".to_string(), f32_value(common.round));
        }
        if let Some(opacity) = common.opacity.as_ref().and_then(|a| a.eval(scope))
            && opacity != 1.0
        {
            map.insert("opacity".to_string(), f32_value(opacity.clamp(0.0, 1.0)));
        }
        if !matches!(common.enter, Enter::None) {
            map.insert("enter".to_string(), Value::String(enter_name(common.enter).to_string()));
        }
        if let Some(key) = &common.key {
            let key = key.eval(scope).display_limited(self.limits.max_text.min(128));
            if !key.is_empty() {
                map.insert("key".to_string(), Value::String(key));
            }
        }
        if common.pulse != 0.0 {
            map.insert("pulse".to_string(), f32_value(common.pulse));
        }
        if let Some(label) = &common.label {
            map.insert(
                "label".to_string(),
                Value::String(label.eval(scope).display_limited(self.limits.max_text)),
            );
        }
    }
}

/// `cover` is the main colour of the entry's cover, or of the song that plays. `coverInk` can be read on it.
fn tint(name: &str, scope: &Scope<'_, '_>) -> Value {
    let plain = match name {
        "cover" => "surfaceRaised",
        "coverInk" => "ink",
        _ => return Value::String(name.to_string()),
    };
    let cover = scope
        .entry()
        .and_then(|item| item.get("cover"))
        .or_else(|| scope.values.root().get("playing")?.get("cover"))
        .and_then(id_i64);
    Value::String(cover.map_or_else(|| plain.to_string(), |id| format!("{name}:{id}")))
}

impl ArgDef {
    fn eval(&self, scope: &Scope<'_, '_>) -> Value {
        match self {
            Self::Static(value) => Value::clone(value),
            Self::Template(template) => template.eval(scope).into_owned(),
            Self::Array(items) => Value::Array(items.iter().map(|item| item.eval(scope)).collect()),
            Self::Object(entries) => {
                let mut map = Map::new();
                for (key, value) in entries {
                    map.insert(key.to_string(), value.eval(scope));
                }
                Value::Object(map)
            }
        }
    }
}

fn action_id(def: &ActionDef, scope: &Scope<'_, '_>) -> Option<String> {
    match def {
        ActionDef::Name(name) => Some(name.to_string()),
        ActionDef::Full { name, args } => {
            let args = args.eval(scope);
            if args.as_object().is_some_and(Map::is_empty) {
                return Some(name.to_string());
            }
            let mut map = Map::new();
            map.insert("name".to_string(), Value::String(name.to_string()));
            map.insert("args".to_string(), args);
            // Other workspace crates may enable serde_json's preserve_order.
            // The same action must keep the same ID in every build.
            let mut value = Value::Object(map);
            value.sort_all_objects();
            serde_json::to_string(&value).ok()
        }
    }
}

fn number_value(def: &ValueDef, scope: &Scope<'_, '_>, _path: &str) -> Value {
    match def {
        ValueDef::Live(live) => live_value(*live),
        ValueDef::Number(number) => {
            let mut map = Map::new();
            map.insert("kind".to_string(), Value::String("fixed".to_string()));
            map.insert("value".to_string(), f32_value(number.clamp(0.0, 1.0)));
            Value::Object(map)
        }
        ValueDef::Template(template) => {
            if let Some(live) = template.live() {
                return live_value(live);
            }
            let number = template
                .eval(scope)
                .as_f64()
                .filter(|n| n.is_finite())
                .map(|n| (n as f32).clamp(0.0, 1.0))
                .unwrap_or(0.0);
            let mut map = Map::new();
            map.insert("kind".to_string(), Value::String("fixed".to_string()));
            map.insert("value".to_string(), f32_value(number));
            Value::Object(map)
        }
    }
}

fn live_value(live: Live) -> Value {
    let mut map = Map::new();
    map.insert("kind".to_string(), Value::String("live".to_string()));
    map.insert("value".to_string(), Value::String(live_name(live).to_string()));
    Value::Object(map)
}

fn fixed_text(text: String) -> Value {
    let mut map = Map::new();
    map.insert("kind".to_string(), Value::String("fixed".to_string()));
    map.insert("value".to_string(), Value::String(text));
    Value::Object(map)
}

fn optional_text(template: Option<&Template>, scope: &Scope<'_, '_>, max: usize) -> Value {
    let Some(template) = template else {
        return Value::Null;
    };
    let text = template.eval(scope).display_limited(max);
    if text.is_empty() {
        Value::Null
    } else {
        Value::String(text)
    }
}

fn f32_value(value: f32) -> Value {
    let finite = if value.is_finite() { f64::from(value) } else { 0.0 };
    serde_json::Number::from_f64(finite)
        .map(Value::Number)
        .unwrap_or(Value::from(0.0))
}

fn id_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64().or_else(|| {
            let f = number.as_f64()?;
            (f.is_finite() && f.fract() == 0.0 && (i64::MIN as f64..=i64::MAX as f64).contains(&f)).then_some(f as i64)
        }),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn loading_art(reference: &str) -> Value {
    let mut map = Map::new();
    map.insert("kind".to_string(), Value::String("loading".to_string()));
    map.insert("fallback".to_string(), Value::String(reference.to_string()));
    Value::Object(map)
}

fn bind_value(bind: &Bind) -> Value {
    let mut map = Map::new();
    match bind {
        Bind::Ambient { sound } => {
            map.insert("kind".to_string(), Value::String("ambient".to_string()));
            map.insert("sound".to_string(), Value::String(sound.to_string()));
        }
        other => {
            let kind = match other {
                Bind::Volume => "volume",
                Bind::Position => "position",
                Bind::Speed => "speed",
                Bind::Pitch => "pitch",
                Bind::Crossfade => "crossfade",
                Bind::Shuffle => "shuffle",
                Bind::Repeat => "repeat",
                Bind::Liked => "liked",
                Bind::Muted => "muted",
                Bind::Eq => "eq",
                Bind::Autoplay => "autoplay",
                _ => "volume",
            };
            map.insert("kind".to_string(), Value::String(kind.to_string()));
        }
    }
    Value::Object(map)
}

fn live_name(live: Live) -> &'static str {
    match live {
        Live::Position => "position",
        Live::Left => "left",
        Live::Progress => "progress",
        Live::Volume => "volume",
        Live::Level => "level",
        Live::Beat => "beat",
        Live::Clock => "clock",
        Live::Sleep => "sleep",
        _ => "position",
    }
}

fn align_name(align: Align) -> &'static str {
    match align {
        Align::Start => "start",
        Align::Center => "center",
        Align::End => "end",
        Align::Stretch => "stretch",
        _ => "start",
    }
}

fn justify_name(justify: Justify) -> &'static str {
    match justify {
        Justify::Start => "start",
        Justify::Center => "center",
        Justify::End => "end",
        Justify::Between => "between",
        _ => "start",
    }
}

fn text_align_name(align: TextAlign) -> &'static str {
    match align {
        TextAlign::Start => "start",
        TextAlign::Center => "center",
        TextAlign::End => "end",
        _ => "start",
    }
}

fn role_name(role: TextRole) -> &'static str {
    match role {
        TextRole::Display => "display",
        TextRole::Title => "title",
        TextRole::Body => "body",
        TextRole::Label => "label",
        TextRole::Mono => "mono",
        TextRole::Numeral => "numeral",
        _ => "body",
    }
}

fn enter_name(enter: Enter) -> &'static str {
    match enter {
        Enter::Fade => "fade",
        Enter::Slide => "slide",
        Enter::Type => "type",
        _ => "none",
    }
}

fn chart_name(style: ChartStyle) -> &'static str {
    match style {
        ChartStyle::Bars => "bars",
        ChartStyle::Line => "line",
        ChartStyle::Heat => "heat",
        _ => "bars",
    }
}

fn button_look_name(look: ButtonLook) -> &'static str {
    match look {
        ButtonLook::Filled => "filled",
        ButtonLook::Soft => "soft",
        ButtonLook::Plain => "plain",
        _ => "soft",
    }
}

fn fit_name(fit: Fit) -> &'static str {
    match fit {
        Fit::Cover => "cover",
        Fit::Contain => "contain",
        _ => "cover",
    }
}

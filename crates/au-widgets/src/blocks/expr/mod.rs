//! Templates, filters and conditions, parsed once when a widget is prepared.

mod condition;
mod format;

use au_contracts::home::Size;
use au_contracts::widget::Live;
use serde_json::{Map, Value};

use super::values::{Values, get_path};

pub(crate) use self::condition::{Condition, Operand};
pub(crate) use self::format::push_json_number;

/// A path from the widget or from the current `each` item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Path {
    text: String,
}

impl Path {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err("a value path cannot be empty".into());
        }
        for segment in trimmed.split('.') {
            if segment.is_empty() {
                return Err(format!("the path \"{trimmed}\" has an empty part"));
            }
            if segment
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '{' | '}' | '|' | '='))
            {
                return Err(format!(
                    "the path \"{trimmed}\" contains a character that does not belong in it"
                ));
            }
        }
        Ok(Self {
            text: trimmed.to_string(),
        })
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.text
    }

    pub(crate) fn live(&self) -> Option<Live> {
        let name = self.text.strip_prefix("live.")?;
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
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Filter {
    Time,
    Hours,
    Number,
    Percent,
    Clock,
    Date,
    Day,
    Ago,
    Upper,
    Round,
    Or(String),
    Plural(String, String),
    /// From one range to another, never beyond its ends.
    Scale([f64; 4]),
}

impl Filter {
    fn parse(part: &str) -> Result<Self, String> {
        let part = part.trim();
        let (name, arg) = match part.split_once(':') {
            Some((name, arg)) => (name.trim(), Some(arg)),
            None => (part, None),
        };
        let no_arg = || {
            if arg.is_some() {
                Err(format!("the filter \"{name}\" takes no argument"))
            } else {
                Ok(())
            }
        };
        match name {
            "time" => {
                no_arg()?;
                Ok(Self::Time)
            }
            "hours" => {
                no_arg()?;
                Ok(Self::Hours)
            }
            "number" => {
                no_arg()?;
                Ok(Self::Number)
            }
            "percent" => {
                no_arg()?;
                Ok(Self::Percent)
            }
            "clock" => {
                no_arg()?;
                Ok(Self::Clock)
            }
            "date" => {
                no_arg()?;
                Ok(Self::Date)
            }
            "day" => {
                no_arg()?;
                Ok(Self::Day)
            }
            "ago" => {
                no_arg()?;
                Ok(Self::Ago)
            }
            "upper" => {
                no_arg()?;
                Ok(Self::Upper)
            }
            "round" => {
                no_arg()?;
                Ok(Self::Round)
            }
            "or" => match arg {
                Some(text) => Ok(Self::Or(cut_chars(text.trim(), 500))),
                None => Err("the filter \"or\" needs a text, as in or:Single".into()),
            },
            "plural" => match arg {
                Some(text) => {
                    let Some((one, many)) = text.split_once(',') else {
                        return Err("the filter \"plural\" needs two words, as in plural:song,songs".into());
                    };
                    Ok(Self::Plural(cut_chars(one.trim(), 500), cut_chars(many.trim(), 500)))
                }
                None => Err("the filter \"plural\" needs two words, as in plural:song,songs".into()),
            },
            "scale" => {
                let ends = arg
                    .map(|text| {
                        text.split(',')
                            .map(|n| n.trim().parse::<f64>())
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .and_then(Result::ok)
                    .and_then(|ends| <[f64; 4]>::try_from(ends).ok())
                    .filter(|ends| ends.iter().all(|n| n.is_finite()) && ends[0] != ends[1]);
                ends.map(Self::Scale)
                    .ok_or_else(|| "the filter \"scale\" needs four numbers, as in scale:0,300,6,14".into())
            }
            "" => Err("there is an empty filter after '|'".into()),
            other => Err(format!("unknown filter \"{other}\"")),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Slot {
    pub(crate) path: Path,
    pub(crate) filters: Vec<Filter>,
}

#[derive(Clone, Debug)]
enum Piece {
    Literal(String),
    Slot(Slot),
}

#[derive(Clone, Debug)]
pub(crate) struct Template {
    pieces: Vec<Piece>,
}

impl Template {
    /// Parses `{path|filter}` anywhere in the text. `{{` and `}}` stand for literal braces.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        const MAX_LITERAL: usize = 500;
        let mut pieces: Vec<Piece> = Vec::new();
        let mut literal = String::new();
        let mut literal_chars = 0usize;
        let bytes = text.as_bytes();
        let mut at = 0;
        while let Some(byte) = bytes.get(at).copied() {
            match byte {
                b'{' if bytes.get(at + 1).copied() == Some(b'{') => {
                    if literal_chars < MAX_LITERAL {
                        literal.push('{');
                        literal_chars += 1;
                    }
                    at += 2;
                }
                b'}' if bytes.get(at + 1).copied() == Some(b'}') => {
                    if literal_chars < MAX_LITERAL {
                        literal.push('}');
                        literal_chars += 1;
                    }
                    at += 2;
                }
                b'{' => {
                    let start = at + 1;
                    let Some(tail) = text.get(start..) else {
                        return Err("a '{' is missing its '}'".into());
                    };
                    let Some(rel) = tail.find('}') else {
                        return Err("a '{' is missing its '}'".into());
                    };
                    let end = start + rel;
                    let Some(inner) = text.get(start..end) else {
                        return Err("a '{' is missing its '}'".into());
                    };
                    if inner.contains('{') {
                        return Err("a '{' cannot stand inside another value".into());
                    }
                    let slot = parse_slot(inner)?;
                    if !literal.is_empty() {
                        pieces.push(Piece::Literal(std::mem::take(&mut literal)));
                        literal_chars = 0;
                    }
                    pieces.push(Piece::Slot(slot));
                    at = end + 1;
                }
                _ => {
                    let Some(ch) = text.get(at..).and_then(|rest| rest.chars().next()) else {
                        break;
                    };
                    if literal_chars < MAX_LITERAL {
                        literal.push(ch);
                        literal_chars += 1;
                    }
                    at += ch.len_utf8();
                }
            }
        }
        if !literal.is_empty() {
            pieces.push(Piece::Literal(literal));
        }
        Ok(Self { pieces })
    }

    pub(crate) fn literal(text: String) -> Self {
        Self {
            pieces: vec![Piece::Literal(text)],
        }
    }

    pub(crate) fn empty() -> Self {
        Self { pieces: Vec::new() }
    }

    pub(crate) fn slots(&self) -> impl Iterator<Item = &Slot> {
        self.pieces.iter().filter_map(|piece| match piece {
            Piece::Slot(slot) => Some(slot),
            Piece::Literal(_) => None,
        })
    }

    /// A single `{path|filter}` with nothing else around it.
    pub(crate) fn lone(&self) -> Option<&Slot> {
        match self.pieces.as_slice() {
            [Piece::Slot(slot)] => Some(slot),
            _ => None,
        }
    }

    /// The `live.*` name when the whole string is one bare live value.
    pub(crate) fn live(&self) -> Option<Live> {
        let slot = self.lone()?;
        if slot.filters.is_empty() {
            slot.path.live()
        } else {
            None
        }
    }

    pub(crate) fn eval<'v>(&self, cx: &Scope<'v, '_>) -> Resolved<'v> {
        if let [Piece::Slot(slot)] = self.pieces.as_slice() {
            let value = eval_slot(slot, cx);
            if slot.filters.is_empty() {
                return value;
            }
            return Resolved::Owned(Value::String(value.display_limited(500)));
        }
        const MAX_OUT: usize = 500;
        let mut out = String::new();
        let mut written = 0usize;
        for piece in &self.pieces {
            match piece {
                Piece::Literal(text) => push_limited(&mut out, &mut written, text, MAX_OUT),
                Piece::Slot(slot) => {
                    let value = eval_slot(slot, cx);
                    let mut part = String::new();
                    value.push_display(&mut part);
                    push_limited(&mut out, &mut written, &part, MAX_OUT);
                }
            }
        }
        Resolved::Owned(Value::String(out))
    }
}

fn push_limited(out: &mut String, written: &mut usize, text: &str, max: usize) {
    for ch in text.chars() {
        if *written >= max {
            break;
        }
        out.push(ch);
        *written += 1;
    }
}

fn cut_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        text.chars().take(max).collect()
    }
}

fn parse_slot(inner: &str) -> Result<Slot, String> {
    let mut parts = inner.split('|');
    let path = Path::parse(parts.next().unwrap_or(""))?;
    let mut filters = Vec::new();
    for part in parts {
        filters.push(Filter::parse(part)?);
    }
    Ok(Slot { path, filters })
}

/// One `each` item visible to the expressions inside it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Local<'v> {
    pub(crate) item: &'v Value,
    pub(crate) index: u64,
}

pub(crate) struct Scope<'a, 'b> {
    pub(crate) values: &'a Values,
    pub(crate) locals: &'b [Local<'a>],
    pub(crate) size: Size,
}

impl<'a, 'b> Scope<'a, 'b> {
    pub(crate) fn new(values: &'a Values, locals: &'b [Local<'a>], size: Size) -> Self {
        Self { values, locals, size }
    }

    /// The entry of the innermost `each`.
    pub(crate) fn entry(&self) -> Option<&'a Value> {
        self.locals.last().map(|local| local.item)
    }

    pub(crate) fn resolve(&self, path: &Path) -> Resolved<'a> {
        let text = path.as_str();
        if let Some(local) = self.locals.last() {
            if text == "item" {
                return res_ref(local.item);
            }
            if text == "index" {
                return Resolved::Owned(Value::from(local.index));
            }
            if let Some(rest) = text.strip_prefix("item.") {
                return res_opt(get_path(local.item, rest));
            }
        }
        match text {
            "size" => {
                let mut map = Map::new();
                map.insert("w".to_string(), Value::from(finite_size(self.size.w)));
                map.insert("h".to_string(), Value::from(finite_size(self.size.h)));
                return Resolved::Owned(Value::Object(map));
            }
            "size.w" => return Resolved::Owned(Value::from(finite_size(self.size.w))),
            "size.h" => return Resolved::Owned(Value::from(finite_size(self.size.h))),
            _ => {}
        }
        res_opt(get_path(self.values.root(), text))
    }
}

fn finite_size(value: f32) -> f64 {
    f64::from(if value.is_finite() { value } else { 0.0 })
}

fn res_ref(value: &Value) -> Resolved<'_> {
    if value.is_null() {
        Resolved::Missing
    } else {
        Resolved::Ref(value)
    }
}

fn res_opt(value: Option<&Value>) -> Resolved<'_> {
    match value {
        None | Some(Value::Null) => Resolved::Missing,
        Some(value) => Resolved::Ref(value),
    }
}

fn eval_slot<'v>(slot: &Slot, cx: &Scope<'v, '_>) -> Resolved<'v> {
    let mut value = cx.resolve(&slot.path);
    for filter in &slot.filters {
        value = format::apply_filter(value, filter, cx.values.clock());
    }
    value
}

/// A value while evaluating. Missing is not an error: it shows nothing, until `or:` gives it a word.
#[derive(Clone, Debug)]
pub(crate) enum Resolved<'v> {
    Missing,
    Ref(&'v Value),
    Owned(Value),
}

impl<'v> Resolved<'v> {
    pub(crate) fn as_value(&self) -> Option<&Value> {
        match self {
            Self::Missing => None,
            Self::Ref(value) => Some(value),
            Self::Owned(value) => Some(value),
        }
    }

    pub(crate) fn into_owned(self) -> Value {
        match self {
            Self::Missing => Value::Null,
            Self::Ref(value) => Value::clone(value),
            Self::Owned(value) => value,
        }
    }

    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self.as_value()? {
            Value::Number(number) => number.as_f64().filter(|n| n.is_finite()),
            Value::String(text) => text.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
            _ => None,
        }
    }

    pub(crate) fn display_limited(&self, max: usize) -> String {
        let mut out = String::new();
        match self.as_value() {
            None | Some(Value::Null) => {}
            Some(Value::String(text)) => {
                for ch in text.chars().take(max) {
                    out.push(ch);
                }
            }
            Some(Value::Bool(value)) => out.push_str(if *value { "true" } else { "false" }),
            Some(Value::Number(number)) => {
                let mut number_text = String::new();
                push_json_number(&mut number_text, number);
                for ch in number_text.chars().take(max) {
                    out.push(ch);
                }
            }
            Some(Value::Array(_)) | Some(Value::Object(_)) => {}
        }
        out
    }

    pub(crate) fn push_display(&self, out: &mut String) {
        match self.as_value() {
            None | Some(Value::Null) => {}
            Some(Value::String(text)) => out.push_str(text),
            Some(Value::Bool(value)) => out.push_str(if *value { "true" } else { "false" }),
            Some(Value::Number(number)) => push_json_number(out, number),
            Some(Value::Array(_)) | Some(Value::Object(_)) => {}
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        match self.as_value() {
            None | Some(Value::Null) => true,
            Some(Value::String(text)) => text.is_empty(),
            Some(Value::Array(list)) => list.is_empty(),
            Some(Value::Object(fields)) => fields.is_empty(),
            Some(_) => false,
        }
    }
}

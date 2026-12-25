//! Settings of a widget: all `FieldKind`s and their defaults.

use std::collections::BTreeMap;

use au_contracts::json::Problem;
use au_contracts::widget::SettingField;
use serde_json::{Map, Value, json};

use super::check::valid_color;
use super::problem;

const KINDS: &[&str] = &[
    "text", "number", "toggle", "choice", "color", "icon", "picture", "font", "playlist", "album", "artist", "source",
    "mix", "page", "action",
];

enum DefaultKind {
    Text { max: u16 },
    Number { min: f64, max: f64 },
    Toggle,
    Choice { options: Vec<String> },
    Color,
    TextLike,
    PickOne,
    Action,
}

pub(crate) fn parse(value: Option<&Value>, problems: &mut Vec<Problem>) -> Vec<SettingField> {
    let mut out = Vec::new();
    let Some(value) = value else {
        return out;
    };
    let Some(list) = value.as_array() else {
        problems.push(problem("settings", "settings must be a list"));
        return out;
    };
    let mut keys: BTreeMap<String, usize> = BTreeMap::new();
    for (index, item) in list.iter().enumerate() {
        let base = format!("settings[{index}]");
        let Some(fields) = item.as_object() else {
            problems.push(problem(base, "a setting must be an object"));
            continue;
        };
        if let Some(field) = parse_one(fields, &base, &mut keys, index, problems) {
            out.push(field);
        }
    }
    out
}

fn parse_one(
    fields: &Map<String, Value>,
    base: &str,
    keys: &mut BTreeMap<String, usize>,
    index: usize,
    problems: &mut Vec<Problem>,
) -> Option<SettingField> {
    let key = match fields.get("key") {
        None => {
            problems.push(problem(format!("{base}.key"), "a setting needs a key"));
            None
        }
        Some(Value::String(key)) if valid_key(key) => {
            if let Some(earlier) = keys.insert(key.clone(), index) {
                problems.push(problem(
                    format!("{base}.key"),
                    format!("two settings use the key `{key}` (also settings[{earlier}])"),
                ));
            }
            Some(key.clone())
        }
        Some(Value::String(_)) => {
            problems.push(problem(
                format!("{base}.key"),
                "a setting key starts with a letter and uses letters, digits, _ or -",
            ));
            None
        }
        Some(_) => {
            problems.push(problem(format!("{base}.key"), "a setting key must be text"));
            None
        }
    };
    let label = match fields.get("label") {
        None => {
            problems.push(problem(format!("{base}.label"), "a setting needs a label"));
            None
        }
        Some(Value::String(label)) if !label.trim().is_empty() => Some(label.clone()),
        Some(Value::String(_)) => {
            problems.push(problem(format!("{base}.label"), "a setting label cannot be empty"));
            None
        }
        Some(_) => {
            problems.push(problem(format!("{base}.label"), "a setting label must be text"));
            None
        }
    };
    let kind_name = match fields.get("kind") {
        Some(Value::String(kind)) if KINDS.contains(&kind.as_str()) => kind.clone(),
        Some(Value::String(kind)) => {
            problems.push(problem(
                format!("{base}.kind"),
                format!("`{kind}` is not a setting kind this app knows"),
            ));
            return None;
        }
        Some(_) => {
            problems.push(problem(format!("{base}.kind"), "a setting kind must be text"));
            return None;
        }
        None => {
            problems.push(problem(format!("{base}.kind"), "a setting needs a kind"));
            return None;
        }
    };

    let mut normalized = Map::new();
    normalized.insert("key".into(), Value::String(key.unwrap_or_default()));
    normalized.insert("label".into(), Value::String(label.unwrap_or_default()));
    normalized.insert("kind".into(), Value::String(kind_name.clone()));

    let expected = match kind_name.as_str() {
        "text" => check_text(fields, base, &mut normalized, problems),
        "number" => check_number(fields, base, &mut normalized, problems),
        "toggle" => DefaultKind::Toggle,
        "choice" => check_choice(fields, base, &mut normalized, problems),
        "color" => DefaultKind::Color,
        "icon" | "picture" | "font" | "page" => DefaultKind::TextLike,
        "playlist" | "album" | "artist" | "source" | "mix" => DefaultKind::PickOne,
        "action" => DefaultKind::Action,
        _ => return None,
    };

    let provided = fields.get("default").filter(|value| !value.is_null());
    let default = match provided {
        Some(value) => match default_fits(value, &expected) {
            true => value.clone(),
            false => {
                problems.push(problem(
                    format!("{base}.default"),
                    "the default value does not fit this setting",
                ));
                fallback_default(&expected)
            }
        },
        None => fallback_default(&expected),
    };
    normalized.insert("default".into(), default);

    match serde_json::from_value::<SettingField>(Value::Object(normalized)) {
        Ok(field) => Some(field),
        Err(error) => {
            problems.push(problem(base, format!("this setting could not be read: {error}")));
            None
        }
    }
}

fn valid_key(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    key.len() <= 32
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn check_text(
    fields: &Map<String, Value>,
    base: &str,
    normalized: &mut Map<String, Value>,
    problems: &mut Vec<Problem>,
) -> DefaultKind {
    let max = match fields.get("max") {
        None => 200u16,
        Some(value) => match value.as_u64().and_then(|number| u16::try_from(number).ok()) {
            Some(number) if number >= 1 => number,
            _ => {
                problems.push(problem(
                    format!("{base}.max"),
                    "max must be a whole number of 1 or more",
                ));
                200
            }
        },
    };
    normalized.insert("max".into(), json!(max));
    DefaultKind::Text { max }
}

fn check_number(
    fields: &Map<String, Value>,
    base: &str,
    normalized: &mut Map<String, Value>,
    problems: &mut Vec<Problem>,
) -> DefaultKind {
    let min = number_field(fields, "min", 0.0, base, problems);
    let max = number_field(fields, "max", 100.0, base, problems);
    let step = number_field(fields, "step", 1.0, base, problems);
    if min > max {
        problems.push(problem(format!("{base}.max"), "max cannot be less than min"));
    }
    if step <= 0.0 {
        problems.push(problem(format!("{base}.step"), "step must be above 0"));
    }
    normalized.insert("min".into(), json!(min));
    normalized.insert("max".into(), json!(max));
    normalized.insert("step".into(), json!(step));
    DefaultKind::Number { min, max }
}

fn number_field(
    fields: &Map<String, Value>,
    key: &str,
    usual: f64,
    base: &str,
    problems: &mut Vec<Problem>,
) -> f64 {
    match fields.get(key) {
        None => usual,
        Some(value) => match value.as_f64() {
            Some(number) if number.is_finite() => number,
            _ => {
                problems.push(problem(
                    format!("{base}.{key}"),
                    format!("{key} must be a finite number"),
                ));
                usual
            }
        },
    }
}

fn check_choice(
    fields: &Map<String, Value>,
    base: &str,
    normalized: &mut Map<String, Value>,
    problems: &mut Vec<Problem>,
) -> DefaultKind {
    let mut options = Vec::new();
    match fields.get("options") {
        Some(Value::Array(list)) if !list.is_empty() => {
            for item in list {
                match item {
                    Value::String(text) if !text.trim().is_empty() => {
                        if options.contains(text) {
                            problems.push(problem(
                                format!("{base}.options"),
                                format!("the choice `{text}` is listed twice"),
                            ));
                        } else {
                            options.push(text.clone());
                        }
                    }
                    _ => problems.push(problem(
                        format!("{base}.options"),
                        "every choice must be a name that is not empty",
                    )),
                }
            }
        }
        Some(Value::Array(_)) => {
            problems.push(problem(format!("{base}.options"), "a choice needs at least one option"));
        }
        Some(_) => {
            problems.push(problem(format!("{base}.options"), "options must be a list"));
        }
        None => {
            problems.push(problem(format!("{base}.options"), "a choice needs options"));
        }
    }
    let value = Value::Array(options.iter().cloned().map(Value::String).collect());
    normalized.insert("options".into(), value);
    DefaultKind::Choice { options }
}

fn default_fits(value: &Value, expected: &DefaultKind) -> bool {
    match expected {
        DefaultKind::Text { max } => value
            .as_str()
            .is_some_and(|text| text.chars().count() <= usize::from(*max)),
        DefaultKind::Number { min, max } => value
            .as_f64()
            .is_some_and(|number| number.is_finite() && number >= *min && number <= *max),
        DefaultKind::Toggle => value.is_boolean(),
        DefaultKind::Choice { options } => value
            .as_str()
            .is_some_and(|text| options.iter().any(|option| option.as_str() == text)),
        DefaultKind::Color => value.as_str().is_some_and(valid_color),
        DefaultKind::TextLike => value.as_str().is_some_and(|text| !text.trim().is_empty()),
        DefaultKind::PickOne => {
            value.as_str().is_some_and(|text| !text.trim().is_empty()) || value.is_i64() || value.is_u64()
        }
        DefaultKind::Action => action_default(value),
    }
}

fn action_default(value: &Value) -> bool {
    match value {
        Value::String(name) => !name.trim().is_empty(),
        Value::Object(fields) => fields
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| !name.trim().is_empty()),
        _ => false,
    }
}

fn fallback_default(expected: &DefaultKind) -> Value {
    match expected {
        DefaultKind::Text { .. } => Value::String(String::new()),
        DefaultKind::Number { min, .. } => json!(*min),
        DefaultKind::Toggle => Value::Bool(false),
        DefaultKind::Choice { options } => options
            .first()
            .map_or(Value::Null, |option| Value::String(option.clone())),
        DefaultKind::Color
        | DefaultKind::TextLike
        | DefaultKind::PickOne
        | DefaultKind::Action => Value::Null,
    }
}

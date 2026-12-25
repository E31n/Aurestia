//! Reading widget.json.
//!
//! `view`, `views` and `data` stay raw JSON here; the block checker of the widgets crate reads them.

mod check;
mod emblem;
mod settings;

use au_contracts::home::{Emblem, Size};
use au_contracts::ids::WidgetId;
use au_contracts::json::Problem;
use au_contracts::widget::{Permission, SettingField, WidgetInfo, WidgetKind, WidgetOrigin, WidgetState};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use self::check::id_fits;
pub(crate) use self::check::{is_device_name, valid_color, valid_id};

/// When a script widget runs again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Refresh {
    /// Whenever something it uses changes.
    #[default]
    State,
    Second,
    Minute,
}

/// A widget.json this app can read and agree with.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub license: String,
    pub min: Size,
    pub default: Size,
    pub max: Size,
    pub uses: Vec<Permission>,
    pub settings: Vec<SettingField>,
    pub emblem: Option<Emblem>,
    pub kind: WidgetKind,
    pub refresh: Refresh,
    /// The script file of a script widget, relative to its folder.
    pub main: Option<String>,
    /// The raw block tree, for `blocks::check` and evaluation.
    pub view: Option<Value>,
    /// Several block trees by size, raw.
    pub views: Option<Value>,
    /// The library lists it asks for, raw.
    pub data: Option<Value>,
}

impl Manifest {
    /// Reads a manifest from JSON text. Every problem is listed, each with its JSON path.
    pub fn parse(text: &str) -> Result<Self, Vec<Problem>> {
        let value: Value = match serde_json::from_str(text) {
            Ok(value) => value,
            Err(error) => return Err(vec![problem("", format!("the manifest is not JSON: {error}"))]),
        };
        Self::parse_value(&value)
    }

    /// Reads a manifest from a JSON value. Every problem is listed.
    pub fn parse_value(value: &Value) -> Result<Self, Vec<Problem>> {
        let Some(fields) = value.as_object() else {
            return Err(vec![problem("", "a widget manifest must be a JSON object")]);
        };
        let mut problems = Vec::new();
        let schema = parse_schema(fields, &mut problems);
        let id = parse_required_text(fields, "id", &mut problems);
        if let Some(id) = &id
            && !valid_id(id)
        {
            problems.push(problem(
                "id",
                "an id uses lowercase letters, digits and hyphens, with single dots between parts",
            ));
        }
        let name = parse_required_text(fields, "name", &mut problems);
        let version = parse_required_text(fields, "version", &mut problems);
        if let Some(version) = &version
            && !check::valid_version(version)
        {
            problems.push(problem(
                "version",
                "a version looks like 1.0.0, with an optional -prerelease or +build",
            ));
        }
        let author = parse_required_text(fields, "author", &mut problems);
        let license = parse_required_text(fields, "license", &mut problems);
        let (min, default, max) = check::size(fields.get("size"), &mut problems);

        let has_view = fields.contains_key("view");
        let has_views = fields.contains_key("views");
        let has_main = fields.contains_key("main");
        let forms = (has_view as usize) + (has_views as usize) + (has_main as usize);
        if forms == 0 {
            problems.push(problem(
                "",
                "a widget needs exactly one of `view`, `views` or `main`",
            ));
        } else if forms > 1 {
            for key in ["view", "views", "main"] {
                if fields.contains_key(key) {
                    problems.push(problem(
                        key,
                        "a widget has exactly one of `view`, `views` and `main`",
                    ));
                }
            }
        }
        let script = has_main && !has_view && !has_views;
        let kind = if script { WidgetKind::Script } else { WidgetKind::Blocks };

        let main = match fields.get("main") {
            None => None,
            Some(Value::String(file)) if check::script_name_ok(file) => Some(file.clone()),
            Some(_) => {
                problems.push(problem("main", "main must be a file name such as main.js"));
                None
            }
        };
        let refresh = match fields.get("refresh") {
            None => Refresh::State,
            Some(Value::String(text)) => match text.as_str() {
                "state" => Refresh::State,
                "second" => Refresh::Second,
                "minute" => Refresh::Minute,
                _ => {
                    problems.push(problem("refresh", "refresh must be state, second or minute"));
                    Refresh::State
                }
            },
            Some(_) => {
                problems.push(problem("refresh", "refresh must be state, second or minute"));
                Refresh::State
            }
        };
        if fields.contains_key("refresh") && !has_main {
            problems.push(problem("refresh", "only a script widget has a refresh"));
        }

        let uses = check::uses(fields.get("uses"), script, &mut problems);
        let settings = settings::parse(fields.get("settings"), &mut problems);
        let emblem = match fields.get("emblem") {
            None => None,
            Some(value) => emblem::parse(value, &mut problems),
        };

        if !problems.is_empty() {
            return Err(problems);
        }
        Ok(Self {
            schema: schema.unwrap_or(1),
            id: id.unwrap_or_default(),
            name: name.unwrap_or_default(),
            version: version.unwrap_or_default(),
            author: author.unwrap_or_default(),
            license: license.unwrap_or_default(),
            min: min.unwrap_or_default(),
            default: default.unwrap_or_default(),
            max: max.unwrap_or_default(),
            uses,
            settings,
            emblem,
            kind,
            refresh,
            main,
            view: fields.get("view").cloned(),
            views: fields.get("views").cloned(),
            data: fields.get("data").cloned(),
        })
    }

    /// What the screens show about this widget.
    pub fn info(&self, origin: WidgetOrigin, grants: Vec<Permission>) -> WidgetInfo {
        WidgetInfo {
            id: WidgetId(self.id.clone()),
            name: self.name.clone(),
            version: self.version.clone(),
            author: self.author.clone(),
            kind: self.kind,
            origin,
            grants,
            min: self.min,
            default: self.default,
            max: self.max,
            settings: self.settings.clone(),
            emblem: self.emblem.clone(),
            state: WidgetState::Ready,
        }
    }
}

pub(crate) fn problem(path: impl Into<String>, message: impl Into<String>) -> Problem {
    Problem {
        path: path.into(),
        message: message.into(),
    }
}

fn parse_schema(fields: &Map<String, Value>, problems: &mut Vec<Problem>) -> Option<u32> {
    match fields.get("schema") {
        None => {
            problems.push(problem("schema", "schema is missing"));
            None
        }
        Some(value) => match value.as_u64() {
            Some(number) if (1..=u64::from(u32::MAX)).contains(&number) => u32::try_from(number).ok(),
            _ => {
                problems.push(problem("schema", "schema must be a whole number of 1 or more"));
                None
            }
        },
    }
}

fn parse_required_text(fields: &Map<String, Value>, key: &str, problems: &mut Vec<Problem>) -> Option<String> {
    match fields.get(key) {
        None => {
            problems.push(problem(key, format!("`{key}` is missing")));
            None
        }
        Some(Value::String(text)) if !text.trim().is_empty() => {
            if text.chars().any(char::is_control) {
                problems.push(problem(key, format!("`{key}` contains a control character")));
                None
            } else {
                Some(text.clone())
            }
        }
        Some(Value::String(_)) => {
            problems.push(problem(key, format!("`{key}` cannot be empty")));
            None
        }
        Some(_) => {
            problems.push(problem(key, format!("`{key}` must be text")));
            None
        }
    }
}

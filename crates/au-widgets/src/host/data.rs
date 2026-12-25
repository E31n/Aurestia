//! A prepared definition is shared by all its tiles. Only the filtered values go to the evaluator.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::task::{Context, Poll};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{Action, Size};
use au_contracts::rt::BoxFut;
use au_contracts::widget::{FieldKind, Permission, WidgetInfo, WidgetKind, WidgetOrigin};
use serde_json::{Value, json};

use crate::blocks::{self, Clock, Prepared, Values};
use crate::catalog::{self, AppData, DataSpec};
use crate::manifest::{Manifest, Refresh, id_fits};

pub(super) struct Definition {
    pub info: WidgetInfo,
    pub view: Option<Prepared>,
    pub main: Option<Arc<str>>,
    pub interval: Option<u64>,
    pub topics: BTreeSet<String>,
    data: BTreeMap<String, Value>,
}

impl Definition {
    pub fn new(raw: &Value, origin: WidgetOrigin, allowed: &[Permission], main: Option<String>) -> Result<Self, CoreError> {
        let manifest = Manifest::parse_value(raw)
            .map_err(|_| CoreError::new(ErrorCode::InvalidInput, "invalid widget manifest"))?;
        if !id_fits(origin, &manifest.id) {
            return Err(CoreError::new(ErrorCode::InvalidInput, "widget id does not match its origin"));
        }
        let mut grants = Vec::new();
        for permission in &manifest.uses {
            if (origin != WidgetOrigin::Installed || allowed.contains(permission)) && !grants.contains(permission) {
                grants.push(permission.clone());
            }
        }
        let info = manifest.info(origin, grants);
        let script = info.kind == WidgetKind::Script;
        let reads = blocks::uses(raw);
        let mut topics = BTreeSet::new();
        for topic in ["system", "theme"] {
            if script || reads.contains(topic) {
                topics.insert(topic.to_string());
            }
        }
        for grant in &info.grants {
            if let Permission::See { topic } = grant
                && (script || reads.contains(topic))
            {
                topics.insert(topic.clone());
            }
        }
        let mut data = BTreeMap::new();
        if info.grants.iter().any(|p| matches!(p, Permission::See { topic } if topic == "library"))
            && let Some(lists) = raw.get("data").and_then(Value::as_object)
        {
            for (name, spec) in lists.iter().take(32) {
                if spec.is_object() && !reserved(name) {
                    data.insert(name.clone(), spec.clone());
                    topics.insert("library".into());
                }
            }
        }
        Ok(Self {
            info,
            view: (!script).then(|| Prepared::new(raw)),
            main: main.map(Arc::from),
            interval: match manifest.refresh {
                Refresh::State => None,
                Refresh::Second => Some(1000),
                Refresh::Minute => Some(60_000),
            },
            topics,
            data,
        })
    }

    pub fn config(&self, mut config: Value) -> Value {
        if !config.is_object() {
            config = json!({});
        }
        for field in &self.info.settings {
            let key = field.key.as_str();
            if config.get(key).is_none() {
                config[key] = field.default.clone();
            }
            match field.kind {
                // A picture is looked up by setting key, never by letting the script see a file path.
                FieldKind::Picture if !config[key].is_null() => config[key] = json!(format!("config.{key}")),
                FieldKind::Source => {
                    if let Some(source) = config[key].as_object_mut() {
                        source.retain(|name, _| matches!(name.as_str(), "id" | "name"));
                    }
                }
                _ => {}
            }
        }
        config
    }

    pub fn values(&self, app: &dyn AppData, config: &Value, size: Size) -> Values {
        let now_ms = app.unix_ms();
        let mut values = Values::empty().with_clock(Clock { now_ms, utc_offset_min: app.utc_offset_min(now_ms) });
        values.set("config", config.clone());
        values.set("size", json!({"w":size.w,"h":size.h}));
        for name in &self.topics {
            if let Some(value) = catalog::topic(name, app) {
                values.set(name, value);
            }
        }
        values
    }
}

fn reserved(name: &str) -> bool {
    matches!(name, "" | "config" | "size" | "live" | "system" | "theme" | "playing" | "queue" | "lyrics"
        | "library" | "stats" | "sources" | "downloads" | "sound" | "data" | "now" | "item" | "index")
}

type Query = BoxFut<'static, Result<Vec<Value>, CoreError>>;

struct List {
    spec: DataSpec,
    items: Vec<Value>,
    query: Option<Query>,
    failed: bool,
}

#[derive(Default)]
pub(super) struct Lists {
    entries: BTreeMap<String, List>,
    invalid: BTreeSet<String>,
    stale: bool,
}

impl Lists {
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    /// Replacing the future cancels a superseded query. Other topics and unchanged settings reuse the
    /// rows already on screen, even if another query is in flight.
    pub fn refresh(&mut self, def: &Definition, values: &Values, size: Size, app: &dyn AppData) {
        self.invalid.clear();
        for (name, raw) in &def.data {
            let mut filled = raw.clone();
            fill(&mut filled, values, size, 0);
            let Ok(spec) = serde_json::from_value::<DataSpec>(filled) else {
                self.invalid.insert(name.clone());
                self.entries.remove(name);
                continue;
            };
            if let Some(old) = self.entries.get_mut(name)
                && old.spec == spec
            {
                if self.stale {
                    old.query = Some(catalog::list(&spec, app));
                }
                continue;
            }
            let query = Some(catalog::list(&spec, app));
            self.entries.insert(name.clone(), List { spec, items: Vec::new(), query, failed: false });
        }
        self.stale = false;
    }

    pub fn add(&self, values: &mut Values, script: bool) {
        let mut data = json!({});
        for (name, list) in &self.entries {
            let rows = Value::Array(list.items.clone());
            if script {
                data[name.as_str()] = rows;
            } else {
                values.set(name, rows);
            }
        }
        if script {
            values.set("now", Value::from(values.clock().now_ms));
            values.set("data", data);
        }
    }

    pub fn failures(&self) -> impl Iterator<Item = &String> {
        self.invalid.iter().chain(self.entries.iter().filter_map(|(name, list)| list.failed.then_some(name)))
    }

    pub fn poll(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        let mut pending = false;
        for list in self.entries.values_mut() {
            if let Some(query) = &mut list.query {
                match query.as_mut().poll(cx) {
                    Poll::Pending => pending = true,
                    Poll::Ready(answer) => {
                        list.query = None;
                        list.failed = answer.is_err();
                        if let Ok(rows) = answer {
                            list.items = rows;
                        }
                    }
                }
            }
        }
        if pending { Poll::Pending } else { Poll::Ready(()) }
    }

    pub fn pending(&self) -> bool {
        self.entries.values().any(|list| list.query.is_some())
    }

    pub fn resolve(&self, action: &mut Action) -> Option<()> {
        let Some(raw) = action.args.get("list") else {
            return Some(());
        };
        // A guest cannot supply an arbitrary serialized PlayTarget.
        let list = self.entries.get(raw.as_str()?)?;
        let args = action.args.as_object_mut()?;
        if list.spec.play_target().is_some() {
            args.insert("list".into(), serde_json::to_value(&list.spec).ok()?);
        } else {
            if args.contains_key("track") {
                return None;
            }
            let ids: Vec<_> = list.items.iter().filter_map(|row| row.get("track").and_then(Value::as_i64)).collect();
            args.remove("list");
            args.insert("track".into(), json!(ids));
        }
        Some(())
    }
}

// Keep the type of a single path. For interpolation and filters the existing text evaluator
// supplies the same escaping, clock and formatting as the view.
fn fill(value: &mut Value, values: &Values, size: Size, depth: usize) {
    if depth > 32 {
        *value = Value::Null;
        return;
    }
    match value {
        Value::String(text) if text.contains('{') || text.contains('}') => {
            if let Some(path) = text.strip_prefix('{').and_then(|s| s.strip_suffix('}'))
                && !path.contains(['{', '}', '|'])
            {
                *value = values.get(path.trim()).cloned().unwrap_or(Value::Null);
            } else {
                let view = json!({"view":{"kind":"text","value":text}});
                let (tree, _) = blocks::evaluate(&view, values, size);
                *value = tree["value"]["value"].clone();
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| fill(item, values, size, depth + 1)),
        Value::Object(fields) => fields.values_mut().for_each(|item| fill(item, values, size, depth + 1)),
        _ => {}
    }
}

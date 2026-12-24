//! Everything a block widget can read while it is evaluated.

use std::collections::BTreeMap;

use au_contracts::home::ArtState;
use serde_json::{Map, Value};

/// The values for one evaluation: app topics (`playing`, `queue`, `system`, `theme` and the rest), `config`, `size`,
/// the lists from `data` and anything the screen fills in (`live.*`). All are fields of one JSON object, so
/// `{playing.title}`, `{config.rows}` and `{songs}` look the same to the evaluator.
#[derive(Clone, Debug)]
pub struct Values {
    root: Value,
    now_ms: i64,
    art: BTreeMap<String, ArtState>,
}

impl Default for Values {
    fn default() -> Self {
        Self {
            root: Value::Object(Map::new()),
            now_ms: 0,
            art: BTreeMap::new(),
        }
    }
}

impl Values {
    /// From a JSON object with the topics, `config`, `size` and the data lists at its top level.
    pub fn new(root: Value) -> Self {
        Self {
            root,
            ..Self::default()
        }
    }

    /// Nothing filled in. Every value is missing.
    pub fn empty() -> Self {
        Self::default()
    }

    /// The root object.
    pub fn root(&self) -> &Value {
        &self.root
    }

    /// A value by dotted path, for example `playing.title`.
    pub fn get(&self, path: &str) -> Option<&Value> {
        get_path(&self.root, path)
    }

    /// Sets one top-level value, creating the root object when needed.
    pub fn set(&mut self, key: &str, value: Value) {
        if !self.root.is_object() {
            self.root = Value::Object(Map::new());
        }
        if let Some(obj) = self.root.as_object_mut() {
            obj.insert(key.to_string(), value);
        }
    }

    /// Milliseconds since the Unix epoch for `ago`, `clock` and `date`. Pure functions never read a clock themselves.
    pub fn now_ms(&self) -> i64 {
        self.now_ms
    }

    pub fn with_now_ms(mut self, now_ms: i64) -> Self {
        self.now_ms = now_ms;
        self
    }

    pub fn set_now_ms(&mut self, now_ms: i64) {
        self.now_ms = now_ms;
    }

    /// A picture state the host resolved for a picture block's `art` reference.
    pub fn set_art(&mut self, reference: impl Into<String>, state: ArtState) {
        self.art.insert(reference.into(), state);
    }

    /// A picture state the host resolved, if any.
    pub fn art(&self, reference: &str) -> Option<&ArtState> {
        self.art.get(reference)
    }
}

/// Walks a dotted path. Numeric segments index arrays.
pub(crate) fn get_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = root;
    for segment in path.split('.') {
        current = match current {
            Value::Object(fields) => fields.get(segment)?,
            Value::Array(list) => list.get(segment.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(current)
}

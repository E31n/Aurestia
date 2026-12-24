//! Reading documents that people share and that come from other versions of the app.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_path_to_error::{Path, Segment};

/// A JSON number can be finite as f64 and become infinite in a document's f32 field.
/// Check these before leaving the field, so the error carries its path. Opaque JSON stays untouched.
pub(crate) fn field<'de, D, T>(from: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + 'static,
{
    let field = Option::<T>::deserialize(from)?;
    if let Some(value) = &field {
        let typed = value as &dyn std::any::Any;
        let number = typed
            .downcast_ref::<f32>()
            .copied()
            .or_else(|| typed.downcast_ref::<Option<f32>>().copied().flatten());
        if number.is_some_and(|n| !n.is_finite()) {
            return Err(serde::de::Error::custom("expected a finite number"));
        }
    }
    Ok(field)
}

/// Something in a document that this app could not use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// `layouts.landscape.tiles[3].style.variant`
    pub path: String,
    pub message: String,
}

/// How many mistakes [`read_tolerant`] puts up with. Every one of them means reading again.
pub const MOST_PROBLEMS: usize = 100;

/// Reads what can be read. A part that cannot is taken out, named, and reading starts again: a field with a default falls
/// back to it, a required one takes along the smallest thing that needs it. `None` when nothing usable is left, or after
/// [`MOST_PROBLEMS`]: such a document is not one of ours.
///
/// A document with problems must not be written over: what was left out would be lost.
pub fn read_tolerant<T: DeserializeOwned>(mut document: Value) -> (Option<T>, Vec<Problem>) {
    let mut problems: Vec<Problem> = Vec::new();
    let mut removed = Vec::new();
    // Only suppress a missing field if we caused that exact error during recovery.
    let mut taken_from: Option<(Vec<Key>, Key)> = None;
    loop {
        let error = match serde_path_to_error::deserialize::<_, T>(&document) {
            Ok(read) => return (Some(read), problems),
            Err(error) => error,
        };
        let path = keys(error.path());
        let message = error.inner().to_string();
        let consequence = taken_from.as_ref().is_some_and(|(parent, key)| {
            parent == &path
                && match key {
                    Key::Index(_) => message.starts_with("invalid length "),
                    Key::Name(removed) => message
                        .strip_prefix("missing field `")
                        .and_then(|field| field.strip_suffix('`'))
                        .is_some_and(|field| field.replace('_', "").eq_ignore_ascii_case(removed)),
                }
        });
        if !consequence {
            problems.push(Problem {
                path: original_path(error.path(), &removed),
                message,
            });
            if problems.len() == MOST_PROBLEMS {
                return (None, problems);
            }
        }
        match take_out(&mut document, path, &mut removed) {
            Some(parent) => taken_from = Some(parent),
            None => return (None, problems),
        }
    }
}

#[derive(Clone, PartialEq)]
enum Key {
    Index(usize),
    Name(String),
}

fn keys(path: &Path) -> Vec<Key> {
    let key = |segment: &Segment| match segment {
        Segment::Seq { index } => Some(Key::Index(*index)),
        Segment::Map { key } => Some(Key::Name(key.clone())),
        Segment::Enum { .. } | Segment::Unknown => None,
    };
    path.iter().filter_map(key).collect()
}

/// Undo index shifts in reverse order. The parent of a removed list entry is recorded
/// in the coordinates at the time of removal, even if a surrounding list later shrinks.
fn original_path(path: &Path, removed: &[(Vec<Key>, usize)]) -> String {
    if removed.is_empty() {
        return path.to_string();
    }
    let mut original = keys(path);
    for (parent, index) in removed.iter().rev() {
        if original.starts_with(parent)
            && let Some(Key::Index(at)) = original.get_mut(parent.len())
            && *at >= *index
        {
            *at += 1;
        }
    }
    let mut text = String::new();
    for key in original {
        match key {
            Key::Name(name) => {
                if !text.is_empty() {
                    text.push('.');
                }
                text.push_str(&name);
            }
            Key::Index(i) => text.push_str(&format!("[{i}]")),
        }
    }
    text
}

/// Removes the part at `path`, or the nearest one above it that is really there. Returns where it was, or nothing when
/// only the document itself is left. Retain the key to distinguish an unrelated missing sibling.
fn take_out(document: &mut Value, mut path: Vec<Key>, removed: &mut Vec<(Vec<Key>, usize)>) -> Option<(Vec<Key>, Key)> {
    while let Some(last) = path.pop() {
        let parent = path.iter().try_fold(&mut *document, |value, key| match key {
            Key::Index(index) => value.get_mut(*index),
            Key::Name(name) => value.get_mut(name.as_str()),
        });
        let taken = match (parent, last.clone()) {
            (Some(Value::Array(list)), Key::Index(index)) if index < list.len() => {
                removed.push((path.clone(), index));
                list.remove(index);
                true
            }
            (Some(Value::Object(fields)), Key::Name(name)) => fields.remove(&name).is_some(),
            _ => false,
        };
        if taken {
            return Some((path, last));
        }
    }
    None
}

//! Reading documents that people share and that come from other versions of the app.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_path_to_error::{Path, Segment};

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
    // Where a part was just taken out. When its parent now misses it, that is the same mistake and not a new one.
    let mut taken_from: Option<Vec<Key>> = None;
    loop {
        let error = match serde_path_to_error::deserialize::<_, T>(&document) {
            Ok(read) => return (Some(read), problems),
            Err(error) => error,
        };
        let path = keys(error.path());
        if taken_from.as_ref() != Some(&path) {
            problems.push(Problem {
                path: error.path().to_string(),
                message: error.inner().to_string(),
            });
            if problems.len() == MOST_PROBLEMS {
                return (None, problems);
            }
        }
        match take_out(&mut document, path) {
            Some(parent) => taken_from = Some(parent),
            None => return (None, problems),
        }
    }
}

#[derive(PartialEq)]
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

/// Removes the part at `path`, or the nearest one above it that is really there. Returns where it was, or nothing when
/// only the document itself is left.
fn take_out(document: &mut Value, mut path: Vec<Key>) -> Option<Vec<Key>> {
    while let Some(last) = path.pop() {
        let parent = path.iter().try_fold(&mut *document, |value, key| match key {
            Key::Index(index) => value.get_mut(*index),
            Key::Name(name) => value.get_mut(name.as_str()),
        });
        let taken = match (parent, last) {
            (Some(Value::Array(list)), Key::Index(index)) if index < list.len() => {
                list.remove(index);
                true
            }
            (Some(Value::Object(fields)), Key::Name(name)) => fields.remove(&name).is_some(),
            _ => false,
        };
        if taken {
            return Some(path);
        }
    }
    None
}

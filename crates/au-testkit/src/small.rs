//! Fakes that need only a few lines.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use au_contracts::error::CoreError;
use au_contracts::ids::{SourceId, TrackId, UnixMs};
use au_contracts::library::{LikeHook, Outgoing, Readings, StateField};
use au_contracts::rt::BoxFut;

use crate::{lock, now};

/// No server wants to hear about likes.
#[derive(Default)]
pub struct FakeLikes {
    calls: Mutex<Vec<String>>,
    failure: Mutex<Option<CoreError>>,
}

impl FakeLikes {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    pub fn fail_next_outgoing(&self, error: CoreError) {
        *lock(&self.failure) = Some(error);
    }

    pub fn calls(&self) -> Vec<String> {
        lock(&self.calls).clone()
    }
}

impl LikeHook for FakeLikes {
    fn outgoing(&self, track: TrackId, field: StateField) -> BoxFut<'_, Result<Vec<Outgoing>, CoreError>> {
        lock(&self.calls).push(format!("outgoing {} {field:?}", track.0));
        now(lock(&self.failure).take().map_or_else(|| Ok(Vec::new()), Err))
    }

    fn scanned(&self, source: SourceId, items: Vec<String>, _: UnixMs) -> BoxFut<'_, Result<bool, CoreError>> {
        lock(&self.calls).push(format!("scanned {} {}", source.0, items.join(" ")));
        now(Ok(true))
    }
}

/// Knows the readings it was given. Everything else reads as it is written.
#[derive(Default)]
pub struct FakeReadings {
    known: BTreeMap<String, String>,
}

impl FakeReadings {
    pub fn of<const N: usize>(known: [(&str, &str); N]) -> Self {
        Self {
            known: known.map(|(text, reading)| (text.into(), reading.into())).into(),
        }
    }
}

impl Readings for FakeReadings {
    fn for_search(&self, text: &str) -> String {
        self.known.get(text).cloned().unwrap_or_else(|| text.into())
    }
}

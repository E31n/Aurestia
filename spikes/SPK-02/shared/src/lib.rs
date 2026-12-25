//! What page and worker say to each other: MessagePack with names, in one `ArrayBuffer` that changes hands (ADR-27).

use au_contracts::engine::{PlaybackSlice, TrackPage};
use au_contracts::widget::WidgetFrame;
use js_sys::{ArrayBuffer, Uint8Array};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use wasm_bindgen::{JsCast, JsValue};

#[derive(Debug, Serialize, Deserialize)]
pub enum ToWorker {
    /// `id` comes back when the sound card has done it.
    Play {
        id: u32,
    },
    Pause {
        id: u32,
    },
    Seek {
        ms: u32,
        id: u32,
    },
    /// More songs, so many per transaction.
    Import {
        songs: u32,
        batch: u32,
    },
    /// Fills the search index again. `batch` 0: with one statement.
    Rebuild {
        batch: u32,
    },
    Search {
        text: String,
        sent: f64,
    },
    /// So many searches in a row, timed inside.
    Race {
        searches: u32,
        rank: bool,
    },
    Sample {
        what: Sample,
        times: u32,
    },
    Clear,
    Persisted {
        granted: Option<bool>,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Sample {
    Slice,
    Frame,
    Songs,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ToPage {
    Ready {
        songs: u32,
        opened_ms: f64,
    },
    /// The second worker is there.
    SoundReady,
    /// Only a page may ask the browser for this.
    AskPersist,
    PersistKnown {
        granted: Option<bool>,
    },
    Hits {
        text: String,
        titles: Vec<String>,
        took_ms: f64,
        sent: f64,
    },
    Done {
        what: String,
        ms: f64,
        longest_ms: f64,
        songs: u32,
    },
    Raced {
        what: String,
        p50_ms: f64,
        p95_ms: f64,
        worst_ms: f64,
        slowest: Vec<f64>,
    },
    Sampled {
        made_ms: f64,
        sent: f64,
        value: Payload,
    },
    Sound(Sound),
    /// Something the user asked for has reached the sound card at this time.
    Acted {
        id: u32,
        at: f64,
    },
    Failed {
        what: String,
        why: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Payload {
    Slice(PlaybackSlice),
    Frame(WidgetFrame),
    Songs(TrackPage),
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Sound {
    pub played_ms: f64,
    /// How often there was nothing to play, and for how long.
    pub gaps: u32,
    pub missing_ms: f64,
    /// Places where the sine does not go on as it should.
    pub jumps: u32,
    pub ring_ms: f64,
    pub least_ring_ms: f64,
}

pub fn pack(value: &impl Serialize) -> Result<ArrayBuffer, String> {
    let bytes = rmp_serde::to_vec_named(value).map_err(|error| error.to_string())?;
    Ok(Uint8Array::from(bytes.as_slice()).buffer())
}

pub fn unpack<T: DeserializeOwned>(data: &JsValue) -> Result<T, String> {
    let buffer = data.dyn_ref::<ArrayBuffer>().ok_or("a message that is no buffer")?;
    rmp_serde::from_slice(&Uint8Array::new(buffer).to_vec()).map_err(|error| error.to_string())
}

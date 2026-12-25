//! What happened. A slice says what is true now and may skip a value, so history, scrobbling and sync live on events.

use std::sync::Mutex;

use au_contracts::ids::{SourceId, TrackId, UnixMs, VersionId};
use au_contracts::model::AudioFormat;
use tokio::sync::mpsc;

use super::lock;
use super::part::Part;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    PlayStarted {
        /// As in `PlaybackSlice::play`.
        play: u64,
        track: TrackId,
        version: VersionId,
        at: UnixMs,
    },
    PlayEnded {
        play: u64,
        track: TrackId,
        version: VersionId,
        started_at: UnixMs,
        /// What the player says, added up when one play needed several loads.
        heard_ms: u32,
        completed: bool,
    },
    QueueEnded,
    /// All of a stream is there, maybe smaller than the original. The file goes away with the song, so whoever wants
    /// it opens it at once.
    StreamArrived {
        track: TrackId,
        format: AudioFormat,
        path: String,
    },
    /// A whole stream is on disk, untouched.
    StreamStored {
        version: VersionId,
        path: String,
    },
    /// The source does not say how long this one is, and now it was opened.
    LengthLearned {
        version: VersionId,
        duration_ms: u32,
    },
    ScanFinished {
        source: SourceId,
    },
    TrackAnalysed {
        track: TrackId,
    },
}

/// Hands every event to every listener.
#[derive(Default)]
pub(super) struct Bus {
    listeners: Mutex<Vec<(Part, mpsc::UnboundedSender<Event>)>>,
}

impl Bus {
    pub fn listen(&self, part: Part) -> mpsc::UnboundedReceiver<Event> {
        let (to, from) = mpsc::unbounded_channel();
        lock(&self.listeners).push((part, to));
        from
    }

    /// The lock is held until everybody has it, so that all hear two events in the same order.
    pub fn emit(&self, event: &Event) {
        lock(&self.listeners).retain(|(_, to)| to.send(event.clone()).is_ok());
    }

    /// Whoever listens for this module still gets what was sent, and then the end.
    pub fn close(&self, part: Part) {
        lock(&self.listeners).retain(|(of, _)| *of != part);
    }
}

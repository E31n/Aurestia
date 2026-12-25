//! What waits in the outbox.

use au_contracts::ids::{SourceId, UnixMs};
use serde::{Deserialize, Serialize};

/// A finished play as ListenBrainz or Last.fm needs it, with the time it began.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Play {
    pub play: u64,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: u32,
    pub started_at: UnixMs,
}

impl Play {
    /// The same play ends once, also after an app restart with the play count beginning again.
    pub(crate) fn dedupe_key(&self) -> String {
        format!("{}:{}", self.play, self.started_at)
    }
}

/// A finished play that belongs to the server source it came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerPlay {
    pub play: u64,
    pub source: SourceId,
    pub item: String,
    pub started_at: UnixMs,
    pub heard_ms: u32,
    pub duration_ms: u32,
}

impl ServerPlay {
    pub(crate) fn dedupe_key(&self) -> String {
        format!("{}:{}", self.play, self.started_at)
    }
}

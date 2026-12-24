//! Which version of a song plays, and in which quality.

use au_contracts::engine::Quality;
use au_contracts::ids::{SourceId, VersionId};
use au_contracts::model::{Availability, Track};
use au_contracts::platform::Network;
use au_contracts::provider::StreamRequest;
use au_contracts::rt::TaskHandle;

use crate::spine::EngineCx;

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// What counts besides the song itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayEnv {
    pub network: Network,
    /// The version the user picked for this song.
    pub prefer: Option<VersionId>,
    pub wifi: Quality,
    pub metered: Quality,
    /// These do not answer at the moment.
    pub offline_sources: Vec<SourceId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub version: VersionId,
    pub request: StreamRequest,
    /// The server makes something smaller of it first.
    pub transcoded: bool,
}

/// `None`: no version can be played. For now it takes the best one that is there, as it is.
pub fn choose(track: &Track, _env: &PlayEnv) -> Option<Choice> {
    let version = track
        .versions
        .iter()
        .find(|version| version.availability != Availability::Missing)?;
    Some(Choice {
        version: version.id,
        request: StreamRequest {
            max_kbps: None,
            accept: Vec::new(),
            start_ms: 0,
        },
        transcoded: false,
    })
}

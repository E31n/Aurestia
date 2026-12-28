//! What one play of a song consists of, and where it can stand.

use au_contracts::audio::{PlayToken, Span};
use au_contracts::error::CoreError;
use au_contracts::ids::{SourceId, TrackId, UnixMs, VersionId};
use au_contracts::model::AudioFormat;

use crate::handlers::playback::find::Found;

/// What the user wants. The backend and the source may need a while for it, or have other plans.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wish {
    Play,
    Pause,
    #[default]
    Stop,
}

/// It begins when a song becomes the current one and is over when something else does, when it is stopped, or at its
/// end. In between it may need several loads.
pub struct Play {
    pub id: u64,
    /// The name of its entry in the queue.
    pub entry: u32,
    pub track: TrackId,
    pub stage: Stage,
    /// Versions that did not work.
    pub tried: Vec<VersionId>,
    /// What was wrong with the last one of them.
    pub error: Option<CoreError>,
    /// The version that was heard last, and where it came from.
    pub version: Option<(VersionId, SourceId)>,
    /// Since when it is heard. Everybody knows about it by then, so everybody has to hear of its end: whoever tells
    /// them takes this away.
    pub heard_since: Option<UnixMs>,
    /// How much was heard of the loads before this one.
    pub heard_ms: u32,
    pub over: Option<Over>,
    /// Somebody looks for the version that the user has picked. Until then the old one plays on.
    pub switching: Option<u64>,
    /// Since when its source gives nothing.
    pub silent_since: Option<u64>,
}

/// Why a play is over, and so what "play" means after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// It came to its end.
    Finished,
    /// Something else came before that.
    Left,
    /// Who presses play again wants to hear this song.
    Stopped,
}

/// Where a play stands. It only changes in [`Player::enter`](super::Player::enter).
#[derive(Default)]
pub enum Stage {
    /// Nobody has done anything for it yet, or it is over.
    #[default]
    Resting,
    /// It is over, and nobody knows yet what comes after it.
    RunningOut,
    /// Somebody looks for something that can be played.
    Finding { job: u64 },
    /// The backend has it.
    Loaded(Load),
    /// Its source has gone silent. It pauses and goes on by itself when the source is back.
    CutOff(CutOff),
    /// Nothing of it can be played.
    Failed(CoreError),
}

/// What the backend has in its hands.
pub struct Load {
    pub token: PlayToken,
    pub found: Box<Found>,
    pub format: AudioFormat,
    /// It is open. From now on there is time for the song after it.
    pub open: bool,
    /// The backend has said that it plays.
    pub runs: bool,
    /// It has paused without being asked, for a phone call or because its output is gone.
    pub paused_itself: bool,
    /// What the backend was asked for and has not confirmed yet. What it says until then is from before.
    pub asked: Option<bool>,
    /// There is nothing to play since this moment.
    pub waiting_since: Option<u64>,
    /// The number of the last seek.
    pub seq: u32,
    pub heard_ms: u32,
    pub buffered: Vec<Span>,
    pub download_percent: Option<u8>,
}

pub struct CutOff {
    /// The backend may still get something for it. `None`: it has given up.
    pub load: Option<Load>,
    pub source: SourceId,
    pub next_check: u64,
    /// Somebody asks the source right now.
    pub checking: Option<u64>,
}

impl Play {
    pub fn new(id: u64, entry: u32, track: TrackId) -> Self {
        Self {
            id,
            entry,
            track,
            stage: Stage::Resting,
            tried: Vec::new(),
            error: None,
            version: None,
            heard_since: None,
            heard_ms: 0,
            over: None,
            switching: None,
            silent_since: None,
        }
    }
}

impl Stage {
    /// For the log.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Resting => "resting",
            Self::RunningOut => "running out",
            Self::Finding { .. } => "finding",
            Self::Loaded(_) => "loaded",
            Self::CutOff(_) => "cut off",
            Self::Failed(_) => "failed",
        }
    }

    pub fn load(&self) -> Option<&Load> {
        match self {
            Self::Loaded(load) => Some(load),
            Self::CutOff(cut) => cut.load.as_ref(),
            _ => None,
        }
    }

    pub fn load_mut(&mut self) -> Option<&mut Load> {
        match self {
            Self::Loaded(load) => Some(load),
            Self::CutOff(cut) => cut.load.as_mut(),
            _ => None,
        }
    }

    /// What is left of it: the load, and the number of what somebody still works on.
    pub fn take_apart(self) -> (Option<Load>, Option<u64>) {
        match self {
            Self::Loaded(load) => (Some(load), None),
            Self::CutOff(cut) => (cut.load, cut.checking),
            Self::Finding { job } => (None, Some(job)),
            Self::Resting | Self::RunningOut | Self::Failed(_) => (None, None),
        }
    }
}

impl Load {
    pub fn new(token: PlayToken, found: Box<Found>, autoplay: bool) -> Self {
        Self {
            token,
            format: found.format(),
            found,
            open: false,
            runs: false,
            paused_itself: false,
            asked: autoplay.then_some(true),
            waiting_since: None,
            seq: 0,
            heard_ms: 0,
            buffered: Vec::new(),
            download_percent: None,
        }
    }

    /// The backend went on to it by itself, so it plays already.
    pub fn following(token: PlayToken, found: Box<Found>, format: Option<AudioFormat>) -> Self {
        let load = Self::new(token, found, false);
        Self {
            format: format.unwrap_or(load.format),
            open: true,
            runs: true,
            ..load
        }
    }

    /// Whether it will play once the backend has done everything it was asked for.
    pub fn will_run(&self) -> bool {
        self.asked.unwrap_or(self.runs)
    }
}

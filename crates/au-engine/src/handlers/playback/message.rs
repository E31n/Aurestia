//! What comes in to the player, and what it wants done.

use std::collections::BTreeSet;

use au_contracts::audio::{AmbientLayer, AudioEvent, DspSettings, PlayItem, PlayToken};
use au_contracts::engine::{Notice, PlayTarget, PlaybackIntent, QueueEntry, QueueIntent};
use au_contracts::error::CoreError;
use au_contracts::ids::{SourceId, TrackId, VersionId};
use au_contracts::model::{AudioFormat, Track};
use tokio::sync::oneshot;

use super::Saved;
use super::find::{Found, Lost, Search};
use crate::spine::Event;

/// Everything that can happen to the player. All of it comes in through one door, so there is always an order in it.
pub enum Input {
    Playback(PlaybackIntent),
    Queue(QueueIntent),
    Park(oneshot::Sender<bool>),
    Audio(AudioEvent),
    /// To the [`Effect::Ask`] with this number.
    Answer {
        job: u64,
        answer: Answer,
    },
    /// Somebody still looks for a version of this song, but knows already what it is.
    Song(Box<Track>),
    /// The moment has come that `Player::alarm` has named.
    Alarm,
    LibraryChanged,
    // A split only follows the named version. A merge moves every occurrence of the old id.
    Reidentified {
        from: TrackId,
        to: QueueEntry,
        split: Option<VersionId>,
    },
    LookAgain,
    RefreshSound,
    /// The song from last time is still the current one: go on with it, or only load it.
    Restored {
        play: u64,
        ms: u32,
        plays: bool,
    },
    BringBack {
        saved: Box<Saved>,
        plays: bool,
        done: Done,
    },
}

/// Tells whoever has brought something back that the screens show it.
pub type Done = oneshot::Sender<Result<(), CoreError>>;

/// What has to be done, in this order. Nothing of it waits.
pub enum Effect {
    // By the backend.
    Load {
        item: PlayItem,
        start_ms: u32,
        autoplay: bool,
    },
    Preload(Option<PlayItem>),
    Play,
    Pause,
    Stop,
    Seek {
        token: PlayToken,
        ms: u32,
        seq: u32,
    },
    Dsp(DspSettings),
    Ambient(Vec<AmbientLayer>),
    Output(Option<String>),

    // For everybody to hear.
    Tell(Event),
    Say(Box<Notice>),
    Report(CoreError),
    BroughtBack(Done),

    /// Work that takes time. The answer comes in later, like everything else.
    Ask {
        job: u64,
        question: Question,
    },
    /// Nobody waits for this answer any more.
    Forget(u64),
}

pub enum Question {
    /// Something that the backend can play.
    Find(Search),
    Measure {
        token: PlayToken,
        path: String,
        format: AudioFormat,
    },
    Expand(PlayTarget),
    /// Songs that go on after these.
    More(Vec<TrackId>),
    Refill {
        seed: TrackId,
        heard: Vec<TrackId>,
        skipped: Option<TrackId>,
    },
    Songs {
        round: u64,
        ids: BTreeSet<TrackId>,
    },
    /// Whether this source answers.
    Health(SourceId),
}

pub enum Answer {
    Found(Result<Box<Found>, Lost>),
    Measured(PlayToken, Option<u32>),
    Expanded(Result<Vec<QueueEntry>, CoreError>),
    More(Vec<QueueEntry>),
    Songs {
        round: u64,
        songs: Vec<(TrackId, Option<Track>)>,
    },
    Health(bool),
}

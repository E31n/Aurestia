//! What to play and how: playback, queues, and the ways to name songs.

use serde::{Deserialize, Serialize};

use super::{TrackFilter, TrackSort};
use crate::audio::{AmbientLayer, EqCurve, GainMode, Span};
use crate::ids::{AlbumId, ArtistId, PlaylistId, QueueId, SourceId, TrackId, VersionId};
use crate::provider::RemoteTrack;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum PlaybackIntent {
    Toggle,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    SeekTo {
        ms: u32,
        /// [`PlaybackSlice::play`](super::PlaybackSlice::play) as the user saw it. When another one plays by now, nothing happens.
        play: u64,
        /// From [`EngineApi::next_seek_sequence`](super::EngineApi::next_seek_sequence). 0: no seek bar waits for it, as with media keys and actions.
        sequence: u64,
    },
    SeekBy {
        delta_ms: i32,
    },
    SetVolume {
        value: f32,
    },
    SetMuted {
        on: bool,
    },
    SetSpeed {
        value: f32,
    },
    SetPitch {
        semitones: f32,
    },
    SetLoop {
        range: Option<Span>,
    },
    SetEq {
        curve: Option<EqCurve>,
    },
    SetUntaggedGain {
        db: f32,
    },
    SetGainMode {
        mode: GainMode,
    },
    SetCrossfade {
        ms: u32,
    },
    SetBalance {
        value: f32,
    },
    SetMono {
        on: bool,
    },
    SetSkipSilence {
        on: bool,
    },
    SetFadeOnPause {
        on: bool,
    },
    SetCrossfadeOnSkip {
        on: bool,
    },
    SetAmbient {
        layers: Vec<AmbientLayer>,
    },
    Sleep {
        mode: SleepMode,
    },
    StopAfterCurrent {
        on: bool,
    },
    SelectVersion {
        track: TrackId,
        version: VersionId,
    },
    /// `None`: whatever the system uses.
    SelectOutput {
        device: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum SleepMode {
    #[default]
    Off,
    After {
        minutes: u32,
    },
    EndOfTrack,
    EndOfQueue,
}

/// An `ordinal` names one entry of a queue: given when it is added, never changed, never used twice in that queue.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum QueueIntent {
    Play {
        what: PlayTarget,
        start: Start,
        shuffle: Option<ShuffleMode>,
    },
    PlayNext {
        what: PlayTarget,
    },
    Append {
        what: PlayTarget,
    },
    /// These four name the queue the user was looking at. When another one is active by now, nothing happens.
    Remove {
        queue: QueueId,
        ordinals: Vec<u32>,
    },
    Move {
        queue: QueueId,
        ordinal: u32,
        /// Also an ordinal. `None`: to the end.
        before: Option<u32>,
    },
    JumpTo {
        queue: QueueId,
        ordinal: u32,
    },
    Clear {
        queue: QueueId,
    },
    SetShuffle {
        mode: ShuffleMode,
    },
    SetRepeat {
        mode: RepeatMode,
    },
    Switch {
        queue: QueueId,
    },
    Create {
        name: String,
        icon: String,
    },
    Rename {
        queue: QueueId,
        name: String,
    },
    Delete {
        queue: QueueId,
    },
}

/// Names songs everywhere, not only for playing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[non_exhaustive]
pub enum PlayTarget {
    Tracks(Vec<TrackId>),
    Album(AlbumId),
    Artist(ArtistId),
    Playlist(PlaylistId),
    Folder {
        source: SourceId,
        path: String,
    },
    Liked,
    Mix(MixKind),
    /// A whole sorted list, without sending its ids.
    List {
        filter: TrackFilter,
        sort: TrackSort,
    },
    /// Results of a live search that the library does not have yet. They are stored first.
    Remote {
        source: SourceId,
        items: Vec<RemoteTrack>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum Start {
    #[default]
    First,
    /// From 0.
    Place { index: u32 },
    /// Right also when the list has changed meanwhile.
    Song { id: TrackId },
    /// Open a single bookmarked song at this position, or seek in place if it is current.
    Bookmark { ms: u32 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum ShuffleMode {
    #[default]
    Off,
    Tracks,
    Albums,
    Smart,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum MixKind {
    SongRadio { seed: TrackId },
    VibeRadio { seed: TrackId },
    ForgottenFavorites,
    RecentlyAdded,
    OnThisDay,
    MostPlayed,
    ForYou,
}

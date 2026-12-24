//! The system player, behind a small trait so tests can run against a fake one.

use au_contracts::error::CoreError;

/// A song as the system player shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    /// A path or an address the system player can load. `None` clears the artwork.
    pub cover: Option<String>,
    pub duration_ms: u32,
}

/// What the system player shows: stopped, or playing or paused at a position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackState {
    Stopped,
    Playing { position_ms: u32 },
    Paused { position_ms: u32 },
}

/// A button of the system player, as it comes.
#[derive(Clone, Debug, PartialEq)]
pub enum SystemEvent {
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    /// Fast-forward (`forward = true`) or rewind by a distance the system does not name.
    Seek {
        forward: bool,
    },
    /// Seek forward or backward by this many milliseconds.
    SeekBy {
        delta_ms: i32,
    },
    SetPosition {
        ms: u32,
    },
    /// 0 to 1, as MPRIS sends it. Values outside are clamped.
    SetVolume {
        value: f64,
    },
    /// The macOS shuffle command.
    SetShuffle {
        on: bool,
    },
    Raise,
    Quit,
}

/// Where a [`System`] hands its buttons.
pub type SystemHandler = Box<dyn Fn(SystemEvent) + Send + 'static>;

/// The player of the system. [`MediaControls`](super::MediaControls) follows the slices and turns these events into
/// intents.
pub trait System: Send + Sync + 'static {
    /// Shows a song, or clears the player with `None`.
    fn set_song(&self, song: Option<&Song>) -> Result<(), CoreError>;
    /// Sets the state and the position.
    fn set_playback(&self, state: PlaybackState) -> Result<(), CoreError>;
    /// Sets the volume, 0 to 1. Only MPRIS shows it.
    fn set_volume(&self, volume: f64) -> Result<(), CoreError>;
    /// Shows whether shuffle is on, or `None` to disable the command. Only macOS has a shuffle command.
    fn set_shuffle(&self, _on: Option<bool>) -> Result<(), CoreError> {
        Ok(())
    }
    /// Hands over the system's buttons.
    fn attach(&self, handler: SystemHandler) -> Result<(), CoreError>;
}

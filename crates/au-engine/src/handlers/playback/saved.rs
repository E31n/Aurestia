//! What of the player outlives the app, or waits while another queue plays.

use au_contracts::audio::DspSettings;
use au_contracts::engine::{RepeatMode, ShuffleMode};
use au_contracts::ids::QueueId;
use au_queue::order::Slot;

#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub queue: QueueId,
    /// All entries, in the order without shuffle. They keep their ordinals.
    pub entries: Vec<Slot>,
    /// The ordinals in the order in which they play.
    pub play_order: Vec<u32>,
    /// The ordinal of the current entry.
    pub current: Option<u32>,
    /// In the current song.
    pub position_ms: u32,
    pub shuffle: ShuffleMode,
    pub repeat: RepeatMode,
    pub dsp: DspSettings,
}

//! Short sounds over the music.

use std::sync::Arc;

use au_contracts::rt::Runtime;
use au_dsp::chain::Block;

use crate::bytes::ByteOpener;

/// Clones belong together: one starts sounds, the other one mixes them.
#[derive(Clone, Debug, Default)]
pub struct ShortSounds;

impl ShortSounds {
    pub fn new(_rt: Arc<dyn Runtime>, _open: Arc<dyn ByteOpener>) -> Self {
        Self
    }

    /// Answers at once. A sound that cannot be played is silence.
    pub fn play(&self, _path: String, _volume: f32) {}

    /// Whether something sounds or is about to, so the output has to run.
    pub fn busy(&self) -> bool {
        false
    }

    /// Adds what sounds now. Called while a block is made, so it never waits.
    pub fn mix(&self, _block: Block<'_>) {}
}

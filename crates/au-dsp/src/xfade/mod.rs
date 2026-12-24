//! Crossfade.

use au_contracts::audio::DspSettings;

use crate::chain::{Block, Node};

#[derive(Debug, Default)]
pub struct XfadeMixer;

impl XfadeMixer {
    pub fn new() -> Self {
        XfadeMixer
    }
}

impl Node for XfadeMixer {
    fn configure(&mut self, _dsp: &DspSettings, _sample_rate: u32, _channels: usize) {}

    fn process(&mut self, _block: Block<'_>) {}

    fn reset(&mut self) {}
}

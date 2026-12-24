//! Rain, fire and other sounds under the music.

use au_contracts::audio::{AmbientLayer, DspSettings};

use crate::chain::{Block, Node};

#[derive(Debug, Default)]
pub struct AmbientMixer;

impl AmbientMixer {
    pub fn new() -> Self {
        AmbientMixer
    }

    pub fn set_layers(&mut self, _layers: &[AmbientLayer]) {}
}

impl Node for AmbientMixer {
    fn configure(&mut self, _dsp: &DspSettings, _sample_rate: u32, _channels: usize) {}

    fn process(&mut self, _block: Block<'_>) {}

    fn reset(&mut self) {}
}

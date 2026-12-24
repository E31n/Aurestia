//! Equaliser with ten bands.

use au_contracts::audio::DspSettings;

use crate::chain::{Block, Node};

#[derive(Debug, Default)]
pub struct EqNode;

impl EqNode {
    pub fn new() -> Self {
        EqNode
    }
}

impl Node for EqNode {
    fn configure(&mut self, _dsp: &DspSettings, _sample_rate: u32, _channels: usize) {}

    fn process(&mut self, _block: Block<'_>) {}

    fn reset(&mut self) {}
}

//! Finds and skips long silence.

use au_contracts::audio::DspSettings;

use crate::chain::{LengthNode, Moved};

#[derive(Debug)]
pub struct SilenceGate {
    channels: usize,
}

impl SilenceGate {
    pub fn new() -> Self {
        Self { channels: 2 }
    }
}

impl Default for SilenceGate {
    fn default() -> Self {
        Self::new()
    }
}

impl LengthNode for SilenceGate {
    fn configure(&mut self, _dsp: &DspSettings, _sample_rate: u32, channels: usize) {
        self.channels = channels.max(1);
    }

    fn process(&mut self, input: &[f32], output: &mut [f32]) -> Moved {
        let frames = (input.len() / self.channels).min(output.len() / self.channels);
        let samples = frames * self.channels;
        output[..samples].copy_from_slice(&input[..samples]);
        Moved {
            used: frames,
            made: frames,
        }
    }

    fn finish(&mut self, _output: &mut [f32]) -> usize {
        0
    }

    fn delay_frames(&self) -> usize {
        0
    }

    fn reset(&mut self) {}
}

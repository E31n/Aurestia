//! Window and decimate once as each block arrives. Keep the overlap, not the song.

use std::f32::consts::TAU;
use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{RealFftPlanner, RealToComplex};

pub(crate) struct Spectrum {
    fft: Arc<dyn RealToComplex<f32>>,
    scratch: Vec<Complex32>,
    bins: Vec<Complex32>,
    window: Vec<f32>,
    frame: Vec<f32>,
    input: Vec<f32>,
    hop: usize,
    filled: usize,
    stride: usize,
    partial: f32,
    count: usize,
    started: bool,
}

impl Spectrum {
    // An integral ratio keeps impulses intact and leaves the actual bin and hop
    // frequencies known even for rates that aren't multiples of 11025.
    pub(crate) fn stride(rate: u32) -> usize {
        ((rate.clamp(8000, 192000) + 5512) / 11025) as usize
    }

    pub(crate) fn new(len: usize, rate: u32, hop: usize, pad_start: bool) -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(len);
        Self {
            scratch: fft.make_scratch_vec(),
            bins: fft.make_output_vec(),
            input: fft.make_input_vec(),
            fft,
            window: (0..len)
                .map(|i| 0.5 - 0.5 * (TAU * i as f32 / len as f32).cos())
                .collect(),
            frame: vec![0.0; len],
            hop,
            filled: if pad_start { len - hop } else { 0 },
            stride: Self::stride(rate),
            partial: 0.0,
            count: 0,
            started: false,
        }
    }

    pub(crate) fn push(&mut self, pcm: &[f32], mut visit: impl FnMut(&[Complex32])) {
        // A box low-pass before decimation. Carry incomplete groups across calls.
        for &sample in pcm {
            if sample.is_finite() {
                self.partial += sample.clamp(-16.0, 16.0);
            }
            self.count += 1;
            if self.count == self.stride {
                self.frame[self.filled] = self.partial / self.stride as f32;
                self.partial = 0.0;
                self.count = 0;
                self.filled += 1;
                if self.filled == self.frame.len() {
                    self.emit(&mut visit);
                }
            }
        }
    }

    pub(crate) fn finish(&mut self, mut visit: impl FnMut(&[Complex32])) {
        if self.count > 0 {
            self.frame[self.filled] = self.partial / self.stride as f32;
            self.filled += 1;
        }
        let overlap = self.frame.len() - self.hop;
        if self.filled > overlap || (!self.started && self.filled > 0) {
            self.frame[self.filled..].fill(0.0);
            self.emit(&mut visit);
        }
    }

    fn emit(&mut self, visit: &mut impl FnMut(&[Complex32])) {
        for ((dest, sample), weight) in self.input.iter_mut().zip(&self.frame).zip(&self.window) {
            *dest = sample * weight;
        }
        if self
            .fft
            .process_with_scratch(&mut self.input, &mut self.bins, &mut self.scratch)
            .is_ok()
        {
            visit(&self.bins);
        }
        self.started = true;
        self.frame.copy_within(self.hop.., 0);
        self.filled = self.frame.len() - self.hop;
    }
}

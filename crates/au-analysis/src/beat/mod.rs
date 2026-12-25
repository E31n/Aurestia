//! Tempo and the grid of beats.

pub(crate) mod spectrum;
mod track;

use realfft::num_complex::Complex32;

use self::spectrum::Spectrum;

/// Beat times are relative to the first sample. A zero tempo means there was
/// too little rhythmic evidence to fit a grid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BeatGrid {
    pub bpm: f32,
    pub confidence: f32,
    pub beats_ms: Vec<u32>,
    /// Index of the strongest beat modulo four, relative to beats_ms[0].
    pub downbeat: u8,
}

/// Estimate the pulse of mono PCM at 8–192 kHz.
pub fn beats(pcm: &[f32], rate: u32) -> BeatGrid {
    let mut analysis = BeatAnalyzer::new(rate, pcm.len());
    analysis.push(pcm);
    analysis.finish()
}

const WINDOW: usize = 256;
const BANDS: usize = 18;

/// Incremental onset analysis. Drop between blocks to cancel.
pub struct BeatAnalyzer {
    spectrum: Spectrum,
    flux: Flux,
    fps: f32,
    delay: f32,
}

impl BeatAnalyzer {
    /// The sample count is a capacity hint for the onset envelope.
    pub fn new(rate: u32, samples: usize) -> Self {
        let rate = rate.clamp(8000, 192000);
        let stride = Spectrum::stride(rate);
        let hz = rate as f32 / stride as f32;
        let hop = (hz / 100.0).round() as usize;
        Self {
            spectrum: Spectrum::new(WINDOW, rate, hop, true),
            flux: Flux::new(hz, samples.div_ceil(stride * hop)),
            fps: hz / hop as f32,
            // Maximum positive slope of a Hann window, plus half a difference step.
            delay: WINDOW as f32 * 0.25 / hop as f32 + 0.5,
        }
    }

    pub fn push(&mut self, pcm: &[f32]) {
        self.spectrum.push(pcm, |bins| self.flux.observe(bins));
    }

    pub fn finish(mut self) -> BeatGrid {
        self.spectrum.finish(|bins| self.flux.observe(bins));
        track::grid(&self.flux.frames, self.fps, self.delay)
    }
}

#[derive(Clone, Copy, Default)]
struct Onset {
    low: f32,
    mid: f32,
    high: f32,
    attack: f32,
}

impl Onset {
    fn strength(self) -> f32 {
        self.low + self.mid + self.high
    }
}

struct Flux {
    edges: [usize; BANDS + 1],
    peak: [f32; BANDS],
    previous: [f32; BANDS],
    frames: Vec<Onset>,
}

impl Flux {
    fn new(hz: f32, capacity: usize) -> Self {
        // Narrower bands below 200 Hz keep the kick distinct from the snare.
        let edges = [
            25, 85, 140, 210, 290, 390, 510, 650, 820, 1020, 1250, 1520, 1830, 2190, 2600, 3080, 3640, 4300, 5200,
        ];
        Self {
            edges: edges.map(|f| ((f as f32 * WINDOW as f32 / hz).ceil() as usize).min(WINDOW / 2 + 1)),
            peak: [0.0; BANDS],
            previous: [0.0; BANDS],
            frames: Vec::with_capacity(capacity),
        }
    }

    fn observe(&mut self, bins: &[Complex32]) {
        let mut onset = Onset::default();
        for (i, edge) in self.edges.windows(2).enumerate() {
            let energy = bins[edge[0]..edge[1]]
                .iter()
                .map(|bin| bin.norm_sqr())
                .sum::<f32>()
                .sqrt();
            // A slowly decaying peak whitens each band independently. Use the
            // same gain on both frames so gain recovery never invents an attack.
            self.peak[i] = (self.peak[i] * 0.988).max(energy);
            let gain = self.peak[i] * 0.12 + 1e-5;
            let rise = ((gain + energy) / (gain + self.previous[i])).max(1.0).ln();
            // Retain some absolute contrast for accents: whitening alone can
            // make a quiet hi-hat as prominent as a kick.
            onset.attack += (energy - self.previous[i]).max(0.0);
            self.previous[i] = energy;
            match i {
                0..=2 => onset.low += rise / 3.0,
                3..=9 => onset.mid += rise / 7.0,
                _ => onset.high += rise / 8.0,
            }
        }
        onset.attack = onset.attack.sqrt();
        self.frames.push(onset);
    }
}

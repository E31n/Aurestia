//! Coefficients shared by the response plot and the audio path.

use std::f64::consts::TAU;

use au_contracts::audio::{EqBand, EqCurve, EqShape};
use biquad::{Coefficients, Type};

const BANDS: usize = EqCurve::CENTRES_HZ.len();
pub(super) const FRAMES: usize = 64;
pub(super) type Stereo = [f64; 2];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Section {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Section {
    fn new(band: &EqBand, rate: u32) -> Option<Self> {
        if !band.on
            || band.gain_db == 0.0
            || !band.gain_db.is_finite()
            || !band.freq_hz.is_finite()
            || !band.q.is_finite()
        {
            return None;
        }
        let db = f64::from(band.gain_db.clamp(-15.0, 15.0));
        let kind = match band.shape {
            EqShape::Peak => Type::PeakingEQ(db),
            EqShape::LowShelf => Type::LowShelf(db),
            EqShape::HighShelf => Type::HighShelf(db),
            _ => return None,
        };
        let frequency = 2.0 * f64::from(band.freq_hz.clamp(10.0, 24_000.0)) / f64::from(rate);
        let q = f64::from(band.q.clamp(0.1, 20.0));
        // Out-of-band centres are inactive, including a filter exactly at Nyquist.
        let Coefficients { a1, a2, b0, b1, b2 } = Coefficients::from_normalized_params(kind, frequency, q).ok()?;
        Some(Self { b0, b1, b2, a1, a2 })
    }

    fn db(self, sin: f64, cos: f64) -> f64 {
        // Multiply numerator and denominator by e^jw before taking their squared magnitudes.
        let power = |a: f64, b: f64, c: f64| ((a + c) * cos + b).powi(2) + ((a - c) * sin).powi(2);
        10.0 * (power(self.b0, self.b1, self.b2) / power(1.0, self.a1, self.a2)).log10()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Filter {
    gain: f64,
    sections: [Section; BANDS],
    count: usize,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            gain: 1.0,
            sections: [Section::default(); BANDS],
            count: 0,
        }
    }
}

impl Filter {
    pub(super) fn new(curve: Option<&EqCurve>, rate: u32) -> Self {
        let mut filter = Self::default();
        if let Some(curve) = curve.filter(|_| rate > 0) {
            if curve.preamp_db.is_finite() {
                filter.gain = 10_f64.powf(f64::from(curve.preamp_db.clamp(-15.0, 15.0)) / 20.0);
            }
            for band in curve.bands.iter().take(BANDS) {
                if let Some(section) = Section::new(band, rate) {
                    filter.sections[filter.count] = section;
                    filter.count += 1;
                }
            }
        }
        filter
    }

    pub(super) fn flat(&self) -> bool {
        self.count == 0 && self.gain == 1.0
    }

    pub(super) fn render(&self, state: &mut History, frames: &mut [Stereo]) {
        for (section, delay) in self.sections[..self.count].iter().zip(&mut state.0) {
            delay.run(*section, frames);
        }
        if self.gain != 1.0 {
            for [left, right] in frames {
                *left *= self.gain;
                *right *= self.gain;
            }
        }
    }
}

/// Magnitude in dB, including the curve's preamp. Frequencies outside the plot stop at DC or Nyquist.
pub fn response(curve: &EqCurve, freqs: &[f32], rate: u32) -> Vec<f32> {
    let filter = Filter::new(Some(curve), rate);
    let preamp = 20.0 * filter.gain.log10();
    freqs
        .iter()
        .map(|&hz| {
            let cycles = (f64::from(hz) / f64::from(rate.max(1))).clamp(0.0, 0.5);
            let (sin, cos) = (TAU * cycles).sin_cos();
            let sections = &filter.sections[..filter.count];
            (preamp + sections.iter().map(|s| s.db(sin, cos)).sum::<f64>()) as f32
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct History([Delay; BANDS]);

impl History {
    pub(super) fn retune(&mut self, old: &Filter, new: &Filter) {
        // Up to the first changed section the two cascades have had exactly the same input.
        let common = old
            .sections
            .iter()
            .zip(&new.sections)
            .take_while(|(a, b)| a == b)
            .count();
        self.0[common..].fill(Delay::default());
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Delay {
    x1: Stereo,
    x2: Stereo,
    y1: Stereo,
    y2: Stereo,
}

impl Delay {
    fn run(&mut self, c: Section, frames: &mut [Stereo]) {
        // Direct form I. The two lanes are independent and only the last term depends on y[n-1].
        let Self {
            mut x1,
            mut x2,
            mut y1,
            mut y2,
        } = *self;
        for frame in frames {
            let x = *frame;
            for i in 0..2 {
                frame[i] = c.b0 * x[i] + c.b1 * x1[i] + c.b2 * x2[i] - c.a2 * y2[i] - c.a1 * y1[i];
            }
            x2 = x1;
            x1 = x;
            y2 = y1;
            y1 = *frame;
        }
        // A silent tail never gets close to f64 subnormals between these short blocks.
        let flush = |x: f64| if x.abs() < 1e-30 { 0.0 } else { x };
        self.x1 = x1.map(flush);
        self.x2 = x2.map(flush);
        self.y1 = y1.map(flush);
        self.y2 = y2.map(flush);
    }
}

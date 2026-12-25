//! Integrated EBU R128 loudness and linear sample peak.

use ebur128::{EbuR128, Mode};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loudness {
    /// Negative infinity for silence or less than one gated block.
    pub lufs: f32,
    /// Largest absolute sample across all channels.
    pub peak: f32,
}

impl Loudness {
    /// ReplayGain 2 reference level. Never amplify silence.
    pub fn gain_db(self) -> f32 {
        if self.lufs.is_finite() { -18.0 - self.lufs } else { 0.0 }
    }
}

/// Measure interleaved PCM, keeping the decoded rate and channel layout.
pub fn loudness(pcm: &[f32], rate: u32, channels: u8) -> Loudness {
    let mut meter = Meter::new(rate, channels);
    meter.push(pcm);
    meter.finish()
}

pub(crate) struct Meter(Option<EbuR128>);

impl Meter {
    pub(crate) fn new(rate: u32, channels: u8) -> Self {
        // A bounded histogram avoids retaining a block history for long recordings.
        let mode = Mode::I | Mode::SAMPLE_PEAK | Mode::HISTOGRAM;
        Self(EbuR128::new(u32::from(channels), rate, mode).ok())
    }

    pub(crate) fn push(&mut self, pcm: &[f32]) {
        if let Some(meter) = &mut self.0
            && meter.add_frames_f32(pcm).is_err()
        {
            self.0 = None;
        }
    }

    pub(crate) fn finish(self) -> Loudness {
        let Some(meter) = self.0 else {
            return Loudness {
                lufs: f32::NEG_INFINITY,
                peak: 0.0,
            };
        };
        let peak = (0..meter.channels())
            .filter_map(|channel| meter.sample_peak(channel).ok())
            .fold(0.0, f64::max);
        Loudness {
            lufs: meter.loudness_global().unwrap_or(f64::NEG_INFINITY) as f32,
            peak: peak as f32,
        }
    }
}

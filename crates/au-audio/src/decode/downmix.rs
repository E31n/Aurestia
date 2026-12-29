//! Map decoder planes to stereo before any resampling, analysis or effects.

use std::f64::consts::FRAC_1_SQRT_2;
use std::io::{Read, Seek, SeekFrom};

use au_contracts::error::{CoreError, ErrorCode};
use symphonia::core::audio::{ChannelLabel, Channels, Position};

use super::errors::io_corrupt;

pub(super) struct ChannelMix {
    input: Channels,
    weights: Vec<[f64; 2]>,
}

impl ChannelMix {
    pub(super) fn new(layout: &Channels) -> Result<Self, CoreError> {
        let weights = match layout.count() {
            0 => {
                return Err(CoreError::new(
                    ErrorCode::Unsupported,
                    "audio track has no channel layout",
                ));
            }
            1 | 2 => Vec::new(),
            _ => stereo_weights(layout)?,
        };
        Ok(Self {
            input: layout.clone(),
            weights,
        })
    }

    pub(super) fn input_channels(&self) -> usize {
        self.input.count()
    }

    pub(super) fn output_channels(&self) -> usize {
        self.input_channels().min(2)
    }

    pub(super) fn validate(&self, actual: &Channels) -> Result<(), CoreError> {
        if self.input_channels() != actual.count() || (!self.weights.is_empty() && &self.input != actual) {
            return Err(CoreError::new(
                ErrorCode::Unsupported,
                format!("decoded channel layout changed from {} to {actual}", self.input),
            ));
        }
        Ok(())
    }

    pub(super) fn apply(&self, samples: &mut Vec<f32>) {
        let width = self.weights.len();
        if width == 0 {
            return;
        }
        // The stereo write cursor always trails the next unread input frame.
        let frames = samples.len() / width;
        for i in 0..frames {
            let mut left = 0.0;
            let mut right = 0.0;
            for (&sample, &[l, r]) in samples[i * width..].iter().zip(&self.weights) {
                // One bad plane must not silence the other speakers.
                if sample.is_finite() {
                    left += f64::from(sample) * l;
                    right += f64::from(sample) * r;
                }
            }
            samples[2 * i] = left as f32;
            samples[2 * i + 1] = right as f32;
        }
        samples.truncate(2 * frames);
    }
}

fn stereo_weights(layout: &Channels) -> Result<Vec<[f64; 2]>, CoreError> {
    let unsupported = || CoreError::new(ErrorCode::Unsupported, format!("unsupported channel layout {layout}"));
    let mut weights = Vec::new();
    let mut seen = Position::empty();
    let mut add = |position| {
        if seen.intersects(position) {
            return Err(unsupported());
        }
        seen.insert(position);
        weights.push(match position {
            Position::FRONT_LEFT => [1.0, 0.0],
            Position::FRONT_RIGHT => [0.0, 1.0],
            Position::FRONT_CENTER => [FRAC_1_SQRT_2; 2],
            Position::REAR_CENTER => [0.5; 2],
            Position::REAR_LEFT | Position::SIDE_LEFT | Position::FRONT_LEFT_CENTER => [FRAC_1_SQRT_2, 0.0],
            Position::REAR_RIGHT | Position::SIDE_RIGHT | Position::FRONT_RIGHT_CENTER => [0.0, FRAC_1_SQRT_2],
            // The main channels already carry bass. LFE is for a separate subwoofer.
            Position::LFE1 => [0.0; 2],
            _ => return Err(unsupported()),
        });
        Ok(())
    };
    match layout {
        // Symphonia canonicalizes positioned buffers in increasing speaker-bit order.
        Channels::Positioned(mask) => {
            for position in mask.iter() {
                add(position)?;
            }
        }
        Channels::Custom(labels) => {
            for label in labels {
                let ChannelLabel::Positioned(position) = label else {
                    return Err(unsupported());
                };
                add(*position)?;
            }
        }
        _ => return Err(unsupported()),
    }
    if !seen.contains(Position::FRONT_LEFT | Position::FRONT_RIGHT) || weights.len() != layout.count() {
        return Err(unsupported());
    }

    // A single gain keeps the stereo image intact even for asymmetric layouts.
    // Leave room for correlated full-scale signals, accumulating in f64.
    let left: f64 = weights.iter().map(|pair| pair[0]).sum();
    let right: f64 = weights.iter().map(|pair| pair[1]).sum();
    let peak = left.max(right);
    for gain in weights.iter_mut().flatten() {
        *gain /= peak;
    }
    Ok(weights)
}

/// Symphonia 0.6.1 infers or repairs WAVE speaker masks by count. Require an
/// explicit matching WAVEFORMATEXTENSIBLE mask before trusting those positions.
pub(super) fn validate_wave(mut source: impl Read + Seek, layout: &Channels) -> Result<(), CoreError> {
    let unsupported = || CoreError::new(ErrorCode::Unsupported, "multichannel WAV requires a valid speaker mask");
    let mut header = [0; 12];
    source.read_exact(&mut header).map_err(io_corrupt)?;
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Err(unsupported());
    }
    loop {
        let mut chunk = [0; 8];
        source.read_exact(&mut chunk).map_err(io_corrupt)?;
        let size = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        if &chunk[..4] == b"fmt " {
            if size < 40 {
                return Err(unsupported());
            }
            let mut fmt = [0; 24];
            source.read_exact(&mut fmt).map_err(io_corrupt)?;
            let mask = u32::from_le_bytes([fmt[20], fmt[21], fmt[22], fmt[23]]);
            if fmt[..2] != [0xfe, 0xff]
                || usize::from(u16::from_le_bytes([fmt[2], fmt[3]])) != layout.count()
                || Position::from_wave_channel_mask(mask)
                    .map(Channels::Positioned)
                    .as_ref()
                    != Some(layout)
            {
                return Err(unsupported());
            }
            return Ok(());
        }
        source
            .seek(SeekFrom::Current(i64::from(size) + i64::from(size & 1)))
            .map_err(io_corrupt)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use symphonia::core::audio::layouts;

    #[test]
    fn same_count_different_speakers() -> Result<(), CoreError> {
        let center = ChannelMix::new(&layouts::CHANNEL_LAYOUT_3P0)?;
        let bass = ChannelMix::new(&layouts::CHANNEL_LAYOUT_2P1)?;
        let mut samples = vec![0.0, 0.0, 1.0];
        let mut other = samples.clone();
        center.apply(&mut samples);
        bass.apply(&mut other);
        assert!(samples[0] > 0.4 && samples[0] == samples[1]);
        assert_eq!(other, [0.0, 0.0]);
        assert!(center.validate(&layouts::CHANNEL_LAYOUT_2P1).is_err());
        Ok(())
    }

    #[test]
    fn explicit_order_and_invalid_samples_are_respected() -> Result<(), CoreError> {
        use ChannelLabel::Positioned;

        let layout = Channels::from(vec![
            Positioned(Position::REAR_RIGHT),
            Positioned(Position::FRONT_RIGHT),
            Positioned(Position::FRONT_LEFT),
            Positioned(Position::REAR_LEFT),
        ]);
        let mix = ChannelMix::new(&layout)?;
        let mut samples = vec![1.0, 0.0, f32::NAN, 0.0, 0.0, f32::INFINITY, 1.0, 1.0];
        mix.apply(&mut samples);
        assert_eq!(samples[0], 0.0);
        assert!(samples[1] > 0.4);
        assert_eq!(samples[2..], [1.0, 0.0]);
        assert!(ChannelMix::new(&Channels::Discrete(6)).is_err());
        assert!(ChannelMix::new(&Channels::Ambisonic(1)).is_err());
        assert!(ChannelMix::new(&Channels::from(vec![Positioned(Position::FRONT_LEFT); 3])).is_err());
        Ok(())
    }

    #[test]
    fn seven_one_keeps_both_surround_pairs_and_headroom() -> Result<(), CoreError> {
        let mix = ChannelMix::new(&layouts::CHANNEL_LAYOUT_7P1)?;
        let mut samples = vec![1.0; 8];
        samples.extend([0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0]);
        mix.apply(&mut samples);
        assert_eq!(samples[..2], [1.0, 1.0]);
        assert!(samples[2] > 0.45 && samples[3] == 0.0);
        Ok(())
    }
}

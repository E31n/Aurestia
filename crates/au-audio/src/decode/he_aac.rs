//! Recognising HE-AAC before the AAC decoder is built.

use symphonia::core::codecs::audio::AudioCodecParameters;
use symphonia::core::codecs::audio::well_known::{CODEC_ID_AAC, profiles};

struct Bits<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit: 0 }
    }

    fn left(&self) -> usize {
        self.data.len().saturating_mul(8).saturating_sub(self.bit)
    }

    fn read(&mut self, count: usize) -> Option<u32> {
        if count > 32 || self.left() < count {
            return None;
        }
        let mut value = 0u32;
        for _ in 0..count {
            let byte = self.data[self.bit / 8];
            let shift = 7 - (self.bit % 8);
            value = (value << 1) | u32::from((byte >> shift) & 1);
            self.bit += 1;
        }
        Some(value)
    }

    fn read_bit(&mut self) -> Option<bool> {
        self.read(1).map(|value| value != 0)
    }
}

fn read_object_type(bits: &mut Bits<'_>) -> Option<u32> {
    let first = bits.read(5)?;
    if first == 31 {
        bits.read(6).map(|rest| rest + 32)
    } else {
        Some(first)
    }
}

fn read_sampling_rate(bits: &mut Bits<'_>) -> Option<()> {
    match bits.read(4)? {
        15 => {
            bits.read(24)?;
        }
        13 | 14 => return None,
        _ => {}
    }
    Some(())
}

pub(super) fn is_he_aac(params: &AudioCodecParameters) -> bool {
    if params.codec != CODEC_ID_AAC {
        return false;
    }
    let high_efficiency = params.profile.is_some_and(|profile| {
        profile == profiles::CODEC_PROFILE_AAC_HE
            || profile == profiles::CODEC_PROFILE_AAC_HE_V2
            || profile == profiles::CODEC_PROFILE_AAC_USAC
    });
    if high_efficiency {
        return true;
    }
    let Some(extra) = params.extra_data.as_deref() else {
        return false;
    };
    asc_signals_sbr(extra).unwrap_or(false)
}

fn asc_signals_sbr(extra: &[u8]) -> Option<bool> {
    let mut bits = Bits::new(extra);
    let object_type = read_object_type(&mut bits)?;
    if object_type == 5 || object_type == 29 {
        return Some(true);
    }
    read_sampling_rate(&mut bits)?;
    bits.read(4)?;
    // GASpecificConfig, as read for the AAC-LC family.
    bits.read_bit()?;
    let depends_on_core = bits.read_bit()?;
    if depends_on_core {
        bits.read(14)?;
    }
    if bits.read_bit()? {
        return None;
    }
    if bits.left() < 16 {
        return Some(false);
    }
    if bits.read(11)? != 0x2B7 {
        return Some(false);
    }
    let extension_type = read_object_type(&mut bits)?;
    if (extension_type == 5 || extension_type == 29) && bits.read_bit()? {
        return Some(true);
    }
    Some(false)
}

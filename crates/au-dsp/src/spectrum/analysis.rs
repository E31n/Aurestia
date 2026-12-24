//! Windowed frames, frequency bands and the per-value envelope follower.

use super::{BASS_BAR_HZ, BASS_LEN, HIGH_HZ, LOW_BAND_HIGH_HZ, LOW_BAND_LOW_HZ, LOW_HZ, MAIN_LEN};

pub(super) struct BarBand {
    pub(super) bass: bool,
    pub(super) start: usize,
    pub(super) end: usize,
}

#[derive(Clone, Copy, Default)]
pub(super) struct WindowStats {
    pub(super) raw_sq: f32,
    pub(super) weighted_sq: f32,
    pub(super) peak: f32,
}

pub(super) fn hann(len: usize) -> Vec<f32> {
    let step = std::f32::consts::TAU / len as f32;
    (0..len)
        .map(|index| 0.5 - 0.5 * (step * index as f32).cos())
        .collect()
}

pub(super) fn plan_bands(sample_rate: u32, bars: usize) -> (Vec<BarBand>, (usize, usize)) {
    let rate = sample_rate.max(1) as f32;
    let nyquist = rate * 0.5;
    let high = HIGH_HZ.min(nyquist * 0.95).max(LOW_HZ * 1.02);
    let mut bands = Vec::with_capacity(bars);
    if bars == 1 {
        bands.push(make_band(rate, (LOW_HZ * high).sqrt(), LOW_HZ, high));
    } else if bars > 1 {
        let ratio = (high / LOW_HZ).powf(1.0 / (bars - 1) as f32);
        let mut edge = LOW_HZ / ratio.sqrt();
        for _ in 0..bars {
            let next_edge = edge * ratio;
            let center = (edge * next_edge).sqrt();
            bands.push(make_band(rate, center, edge, next_edge));
            edge = next_edge;
        }
    }

    let bass_bin_hz = rate / BASS_LEN as f32;
    let low_start = ((LOW_BAND_LOW_HZ / bass_bin_hz).ceil() as usize)
        .max(1)
        .min(BASS_LEN / 2);
    let low_last = ((LOW_BAND_HIGH_HZ / bass_bin_hz).floor() as usize).min(BASS_LEN / 2);
    let low_end = low_last.saturating_add(1).min(BASS_LEN / 2 + 1);
    (bands, (low_start.min(low_end), low_end))
}

fn make_band(sample_rate: f32, center_hz: f32, low_hz: f32, high_hz: f32) -> BarBand {
    let bass = center_hz <= BASS_BAR_HZ;
    let fft_len = if bass { BASS_LEN } else { MAIN_LEN };
    let max_bin = fft_len / 2;
    let bin_hz = sample_rate / fft_len as f32;
    let start = ((low_hz / bin_hz).ceil() as usize).clamp(1, max_bin);
    let last = ((high_hz / bin_hz).floor() as usize).clamp(1, max_bin);
    if last < start {
        let nearest = ((center_hz / bin_hz).round() as usize).clamp(1, max_bin);
        BarBand {
            bass,
            start: nearest,
            end: nearest + 1,
        }
    } else {
        BarBand {
            bass,
            start,
            end: last + 1,
        }
    }
}

pub(super) fn fill_window(
    ring: &[f32],
    write: usize,
    filled: usize,
    window: &[f32],
    out: &mut [f32],
) -> WindowStats {
    let len = out.len();
    let have = filled.min(len);
    let missing = len - have;
    let ring_len = ring.len();
    let start = if write >= have {
        write - have
    } else {
        write + ring_len - have
    };
    out[..missing].fill(0.0);
    let mut stats = WindowStats::default();
    let mut ring_index = start;
    for (slot, &weight) in out[missing..].iter_mut().zip(&window[missing..]) {
        let raw = ring[ring_index];
        let weighted = raw * weight;
        *slot = weighted;
        stats.raw_sq += raw * raw;
        stats.weighted_sq += weighted * weighted;
        let magnitude = raw.abs();
        if magnitude > stats.peak {
            stats.peak = magnitude;
        }
        ring_index += 1;
        if ring_index == ring_len {
            ring_index = 0;
        }
    }
    stats
}

pub(super) fn advance(value: &mut f32, target: f32, attack: f32, fall_step: f32) {
    let target = target.clamp(0.0, 1.0);
    let current = *value;
    let next = if target >= current {
        current + (target - current) * attack
    } else {
        (current - fall_step).max(target)
    };
    *value = next.clamp(0.0, 1.0);
}

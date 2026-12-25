//! Steady waveform extraction from raw PCM samples without per-frame allocation.

use super::signal::BINS;

const WAVE_WINDOW: usize = 1024;
const WAVE_PEAK_FLOOR: f32 = 0.0001;
const WAVE_PEAK_TAU: f32 = 0.45;

/// Extract a steady waveform of length 128 from raw PCM samples.
/// Lightly smooths and locks onto an upward zero crossing in the first half so a held note stands still.
/// Maintains a decaying `peak` so quiet passages remain visible. Never allocates.
pub fn steady_wave(samples: &[f32], peak: &mut f32, dt: f32, out: &mut [f32; BINS]) {
    let dt = dt.clamp(0.0, 1.0);
    let mut raw_peak = 0.0_f32;
    for &s in samples {
        if s.is_finite() {
            raw_peak = raw_peak.max(s.abs());
        }
    }
    *peak = (*peak * (-dt / WAVE_PEAK_TAU).exp()).max(raw_peak);
    if *peak < WAVE_PEAK_FLOOR || samples.len() < 4 {
        if *peak < WAVE_PEAK_FLOOR {
            *peak = 0.0;
        }
        out.fill(0.0);
        return;
    }

    let len = samples.len();
    let span = len.min(WAVE_WINDOW);
    // Keep room for a full window after the crossing when the buffer is large enough.
    let half = if len > span { (len - span).min(len / 2) } else { len / 2 };
    let search_end = half.max(2).min(len);

    let mut start_f = 0.0_f32;
    let mut prev = smoothed_at(samples, 0);
    for i in 1..search_end {
        let curr = smoothed_at(samples, i);
        if prev <= 0.0 && curr > 0.0 {
            let denom = curr - prev;
            let frac = if denom > 0.0 {
                (-prev / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            start_f = (i - 1) as f32 + frac;
            break;
        }
        prev = curr;
    }

    let usable = (len as f32 - 1.0 - start_f).min((span - 1) as f32).max(1.0);
    let step = usable / (BINS - 1) as f32;
    let inv_peak = 1.0 / *peak;
    for (k, slot) in out.iter_mut().enumerate() {
        let pos = start_f + k as f32 * step;
        let idx = (pos as usize).min(len - 1);
        let frac = pos - idx as f32;
        let a = smoothed_at(samples, idx);
        let b = smoothed_at(samples, (idx + 1).min(len - 1));
        *slot = ((a + (b - a) * frac) * inv_peak).clamp(-1.0, 1.0);
    }
}

pub(super) fn decay_peak(peak: &mut f32, dt: f32) {
    *peak *= (-dt / WAVE_PEAK_TAU).exp();
    if *peak < WAVE_PEAK_FLOOR {
        *peak = 0.0;
    }
}

fn smoothed_at(samples: &[f32], index: usize) -> f32 {
    let last = samples.len().saturating_sub(1);
    let clean = |i: usize| {
        let v = samples[i];
        if v.is_finite() { v } else { 0.0 }
    };
    clean(index.saturating_sub(1)) * 0.25 + clean(index) * 0.5 + clean((index + 1).min(last)) * 0.25
}

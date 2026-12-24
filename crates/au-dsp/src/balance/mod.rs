//! Left and right, mono.

use au_contracts::audio::DspSettings;

use crate::chain::ramp::Ramp;

pub(crate) struct BalanceStage {
    balance: Ramp,
    mono: Ramp,
}

impl BalanceStage {
    pub(crate) fn new(dsp: &DspSettings) -> Self {
        Self {
            balance: Ramp::new(balance_target(dsp.balance)),
            mono: Ramp::new(if dsp.mono { 1.0 } else { 0.0 }),
        }
    }

    pub(crate) fn update(&mut self, dsp: &DspSettings, snap: bool, ramp_frames: u32) {
        self.balance.set_target(balance_target(dsp.balance), ramp_frames, snap);
        self.mono
            .set_target(if dsp.mono { 1.0 } else { 0.0 }, ramp_frames, snap);
    }

    pub(crate) fn reset(&mut self) {
        self.balance.snap_to_target();
        self.mono.snap_to_target();
    }

    pub(crate) fn process(&mut self, samples: &mut [f32], channels: usize) {
        if samples.is_empty() || channels == 0 {
            return;
        }
        if channels == 1 {
            return;
        }
        if self.balance.is_settled()
            && self.mono.is_settled()
            && self.balance.current() == 0.0
            && self.mono.current() == 0.0
        {
            return;
        }
        let complete = samples.len() / channels * channels;
        for frame in samples[..complete].chunks_exact_mut(channels) {
            let balance = self.balance.advance();
            let mono = self.mono.advance();
            if mono != 0.0 {
                // Average first so a centered signal keeps its level, then let balance place it.
                let centre = (frame[0] + frame[1]) * 0.5;
                frame[0] += (centre - frame[0]) * mono;
                frame[1] += (centre - frame[1]) * mono;
            }
            let left = if balance > 0.0 { 1.0 - balance } else { 1.0 };
            let right = if balance < 0.0 { 1.0 + balance } else { 1.0 };
            frame[0] *= left;
            frame[1] *= right;
        }
    }
}

fn balance_target(balance: f32) -> f32 {
    if balance.is_finite() {
        balance.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

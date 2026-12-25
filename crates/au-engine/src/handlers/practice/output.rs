//! The player task owns these temporary changes, so a new DSP setting during a fade is scaled too.

use au_contracts::audio::{DspSettings, Span};

use crate::spine::EngineCx;

const FADE_MS: u64 = 20_000;
const STEP_MS: u64 = 100;

#[derive(Default)]
pub(crate) struct Output {
    range: Option<Span>,
    /// Only present during the last twenty seconds. The saved DSP always has the unscaled volume.
    remaining: Option<u64>,
    pub next: Option<u64>,
}

impl Output {
    /// Before every turn, including a late wake from sleep. Returns true when the player must pause this turn.
    pub fn tick(&mut self, cx: &EngineCx) -> bool {
        let slice = cx.slices.playback.get();
        let now = cx.rt.mono_ms();
        let end = slice.sleep.and_then(|sleep| sleep.ends_at_mono_ms);
        let remaining = end.map(|at| at.saturating_sub(now));
        self.next = match (end, remaining) {
            (Some(at), Some(left)) if left > FADE_MS => Some(at - FADE_MS),
            (Some(at), Some(left)) if left > 0 => Some(at - (left - 1) / STEP_MS * STEP_MS),
            _ => None,
        };
        let fading = remaining.filter(|&left| left < FADE_MS);
        if fading == Some(0)
            && let Some(sleep) = slice.sleep
            && !super::clear_timer(cx, sleep)
        {
            return false;
        }
        if fading != self.remaining {
            self.remaining = fading;
            cx.audio.set_dsp(self.adjust(slice.dsp.clone()));
        }
        fading == Some(0)
    }

    pub fn adjust(&self, mut dsp: DspSettings) -> DspSettings {
        if let Some(left) = self.remaining {
            dsp.volume *= left as f32 / FADE_MS as f32;
        }
        dsp
    }

    /// Clear old marks before the player loads the next song.
    pub fn sync_loop(&mut self, cx: &EngineCx) {
        let range = cx.slices.playback.get().loop_range;
        if self.range != range {
            self.range = range;
            cx.audio.set_loop(range);
        }
    }

    /// The backend has received its pause. Restore what the user currently wants to hear on the next play.
    pub fn restore(&mut self, cx: &EngineCx) {
        self.remaining = None;
        cx.audio.set_dsp(cx.slices.playback.get().dsp.clone());
    }
}

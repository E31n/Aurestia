use au_contracts::engine::PlaybackSlice;
use au_contracts::rt::Runtime;
use serde_json::{Value, json};

/// The interval Discord can advance locally without an IPC message per tick.
#[derive(Clone, Copy)]
pub(super) struct Timeline {
    play: u64,
    seek: u64,
    start_ms: i64,
    length_ms: i64,
}

impl Timeline {
    pub fn from_playback(playback: &PlaybackSlice) -> Option<Self> {
        let duration = match playback.duration_ms {
            0 => playback.track.as_ref()?.duration_ms,
            duration => duration,
        };
        let speed = f64::from(playback.dsp.speed);
        if duration == 0 || !speed.is_finite() || speed <= 0. {
            return None;
        }
        // Position is measured at at_mono_ms, possibly before the cover lookup
        // and handshake. Convert media time to wall time at this playback rate.
        let elapsed = (f64::from(playback.position_ms.min(duration)) / speed).round() as i64;
        Some(Self {
            play: playback.play,
            seek: playback.seek_sequence,
            start_ms: i64::try_from(playback.at_mono_ms).ok()?.saturating_sub(elapsed),
            length_ms: (f64::from(duration) / speed).round() as i64,
        })
    }

    pub fn changed(old: Option<Self>, new: Option<Self>) -> bool {
        match (old, new) {
            (None, None) => false,
            (Some(a), Some(b)) => {
                a.play != b.play || a.seek != b.seek || a.length_ms != b.length_ms
                    // Ignore decoder jitter but catch jumps such as an A-B loop.
                    || a.start_ms.abs_diff(b.start_ms) >= 1_000
            }
            _ => true,
        }
    }

    pub fn timestamps(self, clock: &dyn Runtime) -> Value {
        // SET_ACTIVITY uses Unix seconds. Supply both bounds for a listening bar.
        let epoch = clock.unix_ms().saturating_sub(clock.mono_ms() as i64);
        let start = epoch.saturating_add(self.start_ms) / 1_000;
        let seconds = (self.length_ms.saturating_add(500) / 1_000).max(1);
        json!({"start": start, "end": start + seconds})
    }
}

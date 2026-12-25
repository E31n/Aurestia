//! When a play counts.

/// A track must be longer than this to count.
pub const MIN_TRACK_MS: u32 = 30_000;
/// Even a very long track counts after this much was heard.
pub const LONGEST_COUNT_MS: u32 = 4 * 60_000;

/// When a play counts for ListenBrainz and Last.fm: a track longer than 30 seconds that was heard for at least half its
/// duration or four minutes, whichever comes first. Only the time really heard matters, not where the playhead is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrobbleRule {
    duration_ms: u32,
}

impl ScrobbleRule {
    pub fn new(duration_ms: u32) -> Self {
        Self { duration_ms }
    }

    /// How much must have been heard. `None`: the track is too short to count at all.
    pub fn needed_ms(&self) -> Option<u32> {
        if self.duration_ms <= MIN_TRACK_MS {
            return None;
        }
        Some(self.duration_ms.div_ceil(2).min(LONGEST_COUNT_MS))
    }

    pub fn counts(&self, heard_ms: u32) -> bool {
        self.needed_ms().is_some_and(|needed| heard_ms >= needed)
    }
}

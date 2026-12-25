//! lrclib's limits for lookups made ahead of time.

use std::collections::{BTreeSet, VecDeque};

use au_contracts::ids::TrackId;

pub(super) const BACKGROUND_PER_MINUTE: usize = 5;
const WINDOW_MS: u64 = 60_000;

#[derive(Default)]
pub(super) struct Background {
    window: VecDeque<u64>,
    songs: BTreeSet<TrackId>,
}

impl Background {
    /// Reserves one background request if this minute still has room.
    pub(super) fn reserve(&mut self, now: u64) -> bool {
        while let Some(front) = self.window.front().copied() {
            if now.saturating_sub(front) >= WINDOW_MS {
                self.window.pop_front();
            } else {
                break;
            }
        }
        if self.window.len() >= BACKGROUND_PER_MINUTE {
            return false;
        }
        self.window.push_back(now);
        true
    }

    /// Marks a song as looked up ahead of time. `true` when it had not been yet.
    pub(super) fn claim_song(&mut self, track: TrackId) -> bool {
        self.songs.insert(track)
    }

    pub(super) fn unclaim_song(&mut self, track: TrackId) {
        self.songs.remove(&track);
    }

    pub(super) fn is_claimed(&self, track: TrackId) -> bool {
        self.songs.contains(&track)
    }
}

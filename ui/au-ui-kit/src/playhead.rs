//! The time of the song between two slices, and right after somebody has let go of the seek bar.

use au_contracts::engine::{EngineApi, Intent, PlaybackIntent, PlaybackSlice};

/// One per seek bar. The time it shows never jumps back to where the song was before the user moved it.
#[derive(Clone, Debug, Default)]
pub struct Playhead {
    /// Where the finger is just now.
    held: Option<u32>,
    chosen: Option<Chosen>,
}

#[derive(Clone, Copy, Debug)]
struct Chosen {
    ms: u32,
    sequence: u64,
    play: u64,
}

impl Playhead {
    /// The user drags. Only the shown time follows, the music goes on.
    pub fn hold(&mut self, ms: u32) {
        self.held = Some(ms);
    }

    /// The user lets go: the engine seeks, and until it has done so this is the time that is shown.
    pub fn let_go(&mut self, ms: u32, engine: &dyn EngineApi) {
        self.held = None;
        let play = engine.slices().playback.borrow().play;
        let sequence = engine.next_seek_sequence();
        self.chosen = Some(Chosen { ms, sequence, play });
        engine.dispatch(Intent::Playback(PlaybackIntent::SeekTo { ms, play, sequence }));
    }

    /// The time to show at `mono_ms` of the engine's clock.
    pub fn at(&mut self, slice: &PlaybackSlice, mono_ms: u64) -> u32 {
        if let Some(ms) = self.held {
            return ms;
        }
        match self.chosen {
            Some(chosen) if slice.play == chosen.play && slice.seek_sequence < chosen.sequence => chosen.ms,
            _ => {
                self.chosen = None;
                slice.position_at(mono_ms)
            }
        }
    }
}

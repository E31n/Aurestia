//! The intents of one domain that wait for their turn.

use std::collections::VecDeque;
use std::sync::Mutex;

use au_contracts::engine::{Intent, PlaybackIntent};
use tokio::sync::Notify;

use super::lock;
use super::part::Part;

#[derive(Default)]
pub(super) struct Inbox {
    state: Mutex<State>,
    more: Notify,
}

#[derive(Default)]
struct State {
    waiting: VecDeque<(Part, Intent)>,
    closed: bool,
}

impl Inbox {
    /// `false` when nothing is taken in any more.
    pub fn push(&self, part: Part, mut intent: Intent) -> bool {
        let mut state = lock(&self.state);
        if state.closed {
            return false;
        }
        if let Some(old) = Knob::of(&intent).and_then(|knob| state.take_out(&knob)) {
            keep_sequence(&mut intent, &old);
        }
        state.waiting.push_back((part, intent));
        drop(state);
        self.more.notify_one();
        true
    }

    /// `None` once it is closed and empty.
    pub async fn next(&self) -> Option<(Part, Intent)> {
        loop {
            let more = self.more.notified();
            {
                let mut state = lock(&self.state);
                if let Some(next) = state.waiting.pop_front() {
                    return Some(next);
                }
                if state.closed {
                    return None;
                }
            }
            more.await;
        }
    }

    /// What waits is still handed out.
    pub fn close(&self) {
        lock(&self.state).closed = true;
        self.more.notify_one();
    }
}

impl State {
    /// Finds an older turn of the same knob that nobody has seen yet.
    ///
    /// Any other intent in between is a wall. Somebody who turns the volume down, presses play and turns it up a little
    /// must not hear the loud one first, and a speed belongs to the queue that played when it was set.
    fn take_out(&mut self, knob: &Knob) -> Option<Intent> {
        let mut turns = self.waiting.iter().rev().map_while(|(_, intent)| Knob::of(intent));
        let from_the_end = turns.position(|turn| turn == *knob)?;
        let (_, old) = self.waiting.remove(self.waiting.len() - 1 - from_the_end)?;
        Some(old)
    }
}

/// What people turn and drag. Only where it ends up matters, not every place on the way.
#[derive(PartialEq)]
enum Knob {
    Volume,
    /// Within one play of a song. In the next one it is another place.
    Position {
        play: u64,
    },
    Speed,
    Pitch,
    Balance,
    Eq,
    Crossfade,
    Ambient,
}

impl Knob {
    fn of(intent: &Intent) -> Option<Self> {
        let Intent::Playback(intent) = intent else { return None };
        match intent {
            PlaybackIntent::SetVolume { .. } => Some(Self::Volume),
            PlaybackIntent::SeekTo { play, .. } => Some(Self::Position { play: *play }),
            PlaybackIntent::SetSpeed { .. } => Some(Self::Speed),
            PlaybackIntent::SetPitch { .. } => Some(Self::Pitch),
            PlaybackIntent::SetBalance { .. } => Some(Self::Balance),
            PlaybackIntent::SetEq { .. } => Some(Self::Eq),
            PlaybackIntent::SetCrossfade { .. } => Some(Self::Crossfade),
            PlaybackIntent::SetAmbient { .. } => Some(Self::Ambient),
            _ => None,
        }
    }
}

/// A seek bar waits until it hears its number again. A seek without one, from a media key, must not swallow it.
fn keep_sequence(new: &mut Intent, old: &Intent) {
    if let (
        Intent::Playback(PlaybackIntent::SeekTo { sequence: new, .. }),
        Intent::Playback(PlaybackIntent::SeekTo { sequence: old, .. }),
    ) = (new, old)
    {
        *new = (*new).max(*old);
    }
}

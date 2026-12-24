//! What was played before.

/// Ordinals that were heard before the current one, most recent last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    entries: Vec<u32>,
}

impl History {
    /// An empty history.
    pub fn new() -> Self {
        Self::default()
    }

    /// Remembers an entry that was current before the song changed.
    pub fn record(&mut self, ordinal: u32) {
        self.entries.push(ordinal);
    }

    /// Takes the most recent entry off the history.
    pub fn pop(&mut self) -> Option<u32> {
        self.entries.pop()
    }

    /// Drops entries that are no longer wanted.
    pub fn retain(&mut self, keep: impl Fn(u32) -> bool) {
        self.entries.retain(|&ordinal| keep(ordinal));
    }
}

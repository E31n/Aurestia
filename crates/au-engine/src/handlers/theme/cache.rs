//! The palettes of the last covers that were looked at.

use std::collections::BTreeMap;

use au_contracts::ids::CoverId;
use au_theme::palette::Palette;

/// Keeps what was worked out for each cover, oldest use evicted first. `None`: the cover had no usable picture.
pub(super) struct PaletteCache {
    capacity: usize,
    stamp: u64,
    entries: BTreeMap<CoverId, Entry>,
}

struct Entry {
    palette: Option<Palette>,
    used: u64,
}

impl PaletteCache {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            stamp: 0,
            entries: BTreeMap::new(),
        }
    }

    pub(super) fn contains(&self, id: CoverId) -> bool {
        self.entries.contains_key(&id)
    }

    pub(super) fn get(&mut self, id: CoverId) -> Option<Option<Palette>> {
        self.stamp += 1;
        let entry = self.entries.get_mut(&id)?;
        entry.used = self.stamp;
        Some(entry.palette.clone())
    }

    pub(super) fn insert(&mut self, id: CoverId, palette: Option<Palette>) {
        self.stamp += 1;
        if self.entries.len() >= self.capacity
            && !self.entries.contains_key(&id)
            && let Some((&oldest, _)) = self.entries.iter().min_by_key(|(_, entry)| entry.used)
        {
            self.entries.remove(&oldest);
        }
        self.entries.insert(
            id,
            Entry {
                palette,
                used: self.stamp,
            },
        );
    }
}

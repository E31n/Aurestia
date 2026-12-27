//! The queue that plays, and the names of its entries.

use std::cell::Cell;
use std::collections::BTreeSet;

use au_contracts::engine::{QueueEntry, RepeatMode, ShuffleMode, ShuffleRules};
use au_contracts::ids::{QueueId, TrackId, UnixMs};
use au_queue::order::{Advance, Queue, Slot};

use crate::handlers::playback::Saved;

/// An entry that somebody has named is not in the queue any more.
#[derive(Debug)]
pub struct Gone;

/// [`Queue`] counts its entries from 0. Here the count goes on when a new list takes the place of the old one: whoever
/// still holds the name of an old entry must never hit a new one with it.
///
/// Every `ordinal` outside of this file is such a name.
pub struct Entries {
    id: QueueId,
    queue: Queue,
    /// The name of the entry that `queue` calls 0.
    first: u32,
    /// How many names are taken from `first` on, also by entries that have left.
    names: u32,
    revision: u64,
    version: u64,
    preview: Cell<Preview>,
}

#[derive(Clone, Copy, Default)]
struct Preview {
    version: u64,
    next: Option<(u32, TrackId)>,
}

impl Default for Entries {
    /// The only queue there is, until somebody brings back another one. The database counts from 1, too.
    fn default() -> Self {
        Self {
            id: QueueId(1),
            queue: Queue::new(Vec::new(), 0, ShuffleMode::Off, RepeatMode::Off, 0),
            first: 0,
            names: 0,
            revision: 0,
            version: 0,
            preview: Cell::default(),
        }
    }
}

/// A part of the queue in play order.
pub struct Page {
    pub queue: QueueId,
    pub entries: Vec<(u32, QueueEntry)>,
    pub total: u32,
    pub revision: u64,
}

// ---- what is there ------------------------------------------------------------------------------------------

impl Entries {
    pub fn id(&self) -> QueueId {
        self.id
    }

    /// Goes up when entries come, go or move, not when the next song begins.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Goes up with every change.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn shuffle(&self) -> ShuffleMode {
        self.queue.shuffle()
    }

    pub fn repeat(&self) -> RepeatMode {
        self.queue.repeat()
    }

    pub fn count(&self) -> u32 {
        self.queue.in_play_order().len() as u32
    }

    pub fn current(&self) -> Option<(u32, &QueueEntry)> {
        self.queue.current().map(|slot| (self.name(slot), &slot.entry))
    }

    /// Of `current`, from 0.
    pub fn place(&self) -> Option<u32> {
        self.queue.place()
    }

    /// All that stands behind the current entry in play order.
    pub fn behind(&self) -> impl Iterator<Item = (u32, &QueueEntry)> {
        let slots = self.queue.in_play_order().skip(self.first_behind());
        slots.map(move |slot| (self.name(slot), &slot.entry))
    }

    /// The songs of the whole queue in play order.
    pub fn tracks(&self) -> Vec<TrackId> {
        self.queue.in_play_order().map(|slot| slot.entry.track).collect()
    }

    /// At the end of a repeating shuffle, peeking draws the whole next cycle.
    /// Remember only its first entry until the order, modes or current entry change.
    fn preview(&self) -> Option<(u32, TrackId)> {
        let old = self.preview.get();
        if old.version == self.version {
            return old.next;
        }
        let next = self.queue.peek_next().map(|slot| (self.name(slot), slot.entry.track));
        self.preview.set(Preview {
            version: self.version,
            next,
        });
        next
    }

    /// What follows by itself when the current song ends and nobody can play the entries in `but`. Without any, this is
    /// where [`finish`](Self::finish) goes.
    pub fn next_but(&self, but: &[u32]) -> Option<(u32, TrackId)> {
        let next = self.preview()?;
        if !but.contains(&next.0) {
            return Some(next);
        }
        if self.queue.repeat() == RepeatMode::One {
            return None; // it is always the same one
        }
        let behind = self.first_behind();
        let from_the_start = if self.queue.repeat() == RepeatMode::All {
            behind
        } else {
            0
        };
        self.queue
            .in_play_order()
            .skip(behind)
            .chain(self.queue.in_play_order().take(from_the_start))
            .find(|slot| !but.contains(&self.name(slot)))
            .map(|slot| (self.name(slot), slot.entry.track))
    }

    pub fn page(&self, offset: u32, limit: u32) -> Page {
        let slots = self.queue.in_play_order().skip(offset as usize).take(limit as usize);
        Page {
            queue: self.id,
            entries: slots.map(|slot| (self.name(slot), slot.entry.clone())).collect(),
            total: self.count(),
            revision: self.revision,
        }
    }

    /// Every entry in the order without shuffle.
    pub fn slots(&self) -> Vec<Slot> {
        let named = |slot: &Slot| Slot {
            ordinal: self.name(slot),
            entry: slot.entry.clone(),
        };
        self.queue.in_base_order().map(named).collect()
    }

    pub fn play_order(&self) -> Vec<u32> {
        self.queue.in_play_order().map(|slot| self.name(slot)).collect()
    }

    fn name(&self, slot: &Slot) -> u32 {
        self.first.wrapping_add(slot.ordinal)
    }

    /// The other way round. It may well name nothing.
    fn ordinal(&self, name: u32) -> u32 {
        name.wrapping_sub(self.first)
    }

    fn find(&self, name: u32) -> Result<u32, Gone> {
        let ordinal = self.ordinal(name);
        let there = self.queue.in_play_order().any(|slot| slot.ordinal == ordinal);
        if there { Ok(ordinal) } else { Err(Gone) }
    }

    /// When nothing is current, everything is still to come.
    fn first_behind(&self) -> usize {
        self.queue.place().map_or(0, |place| place as usize + 1)
    }

    fn order(&self) -> Vec<u32> {
        self.queue.in_play_order().map(|slot| slot.ordinal).collect()
    }
}

// ---- moving on ----------------------------------------------------------------------------------------------

impl Entries {
    /// The song came to its end. `false`: nothing follows, and it stays the current one.
    pub fn finish(&mut self) -> bool {
        self.advance(Advance::Ended)
    }

    /// Somebody wants the next song although this one is not over. `false` as in `finish`.
    pub fn skip(&mut self) -> bool {
        self.advance(Advance::Skipped)
    }

    fn advance(&mut self, why: Advance) -> bool {
        if self.shuffle() != ShuffleMode::Off
            && self.repeat() == RepeatMode::All
            && self.place().is_some_and(|place| place + 1 == self.count())
        {
            // At the end of a shuffled queue, moving on can also change the order.
            self.change(|queue| {
                queue.advance(why);
            });
            return self.queue.current().is_some();
        }
        self.version += 1;
        self.queue.advance(why).is_some()
    }

    /// `false`: there is nothing before it.
    pub fn back(&mut self) -> bool {
        self.version += 1;
        self.queue.previous().is_some()
    }

    /// The song came to its end, and this is what [`next_but`](Self::next_but) has named.
    pub fn go_to(&mut self, name: u32) {
        let ordinal = self.ordinal(name);
        if self.preview().is_some_and(|(next, _)| next == name) {
            self.finish();
        } else {
            self.version += 1;
            self.queue.jump(ordinal);
        }
    }

    pub fn jump(&mut self, name: u32) -> Result<(), Gone> {
        let ordinal = self.find(name)?;
        self.version += 1;
        self.queue.jump(ordinal);
        Ok(())
    }

    /// Goes to the first entry. `false`: there is none.
    pub fn start_over(&mut self) -> bool {
        let first = self.queue.in_play_order().next().map(|slot| slot.ordinal);
        if let Some(first) = first {
            self.version += 1;
            self.queue.jump(first);
        }
        first.is_some()
    }
}

// ---- changing it --------------------------------------------------------------------------------------------

impl Entries {
    pub fn replace_track(&mut self, from: TrackId, to: &QueueEntry, current_only: bool) {
        if self.queue.replace_track(from, to, current_only) {
            self.version += 1;
            self.revision += 1;
        }
    }

    /// The library persists the measurement. Only the displayed queue needs refreshing.
    pub fn learn_length(&mut self, track: TrackId, duration_ms: u32) {
        if self.queue.learn_length(track, duration_ms) {
            self.version += 1;
        }
    }

    pub fn fill_lengths(&mut self, songs: &super::songs::Songs) {
        if self
            .queue
            .fill_lengths(|id| songs.get(id).map_or(0, |song| song.duration_ms))
        {
            self.version += 1;
        }
    }

    /// A new list, from the entry at `start` on.
    pub fn replace(
        &mut self,
        list: Vec<QueueEntry>,
        start: Option<usize>,
        shuffle: ShuffleMode,
        seed: u64,
        rules: ShuffleRules,
        now: UnixMs,
    ) {
        self.first = self.first.wrapping_add(self.names);
        self.names = list.len() as u32;
        self.queue = Queue::with_rules(list, start, shuffle, self.queue.repeat(), seed, rules, now);
        self.version += 1;
        self.revision += 1;
    }

    /// Another queue, or the one from last time. Its entries keep their names.
    pub fn bring_back(&mut self, saved: Saved, seed: u64, rules: ShuffleRules, now: UnixMs) {
        let first = saved.entries.iter().map(|slot| slot.ordinal).min().unwrap_or(0);
        let ordinal = |name: u32| name.wrapping_sub(first);
        let slots: Vec<Slot> = saved
            .entries
            .into_iter()
            .map(|slot| Slot {
                ordinal: ordinal(slot.ordinal),
                entry: slot.entry,
            })
            .collect();
        let play: Vec<u32> = saved.play_order.into_iter().map(ordinal).collect();
        let current = saved.current.map(ordinal);
        let last = slots.iter().map(|slot| slot.ordinal).max();

        self.id = saved.queue;
        self.first = first;
        self.names = last.map_or(0, |last| last.wrapping_add(1));
        self.queue = Queue::restore(slots, &play, current, saved.shuffle, saved.repeat, seed);
        self.queue.restore_rules(rules, now);
        self.version += 1;
        self.revision += 1;
    }

    pub fn play_next(&mut self, list: Vec<QueueEntry>) {
        self.names = self.names.wrapping_add(list.len() as u32);
        self.change(|queue| queue.play_next(list));
    }

    pub fn append(&mut self, list: Vec<QueueEntry>) {
        self.names = self.names.wrapping_add(list.len() as u32);
        self.change(|queue| queue.append(list));
    }

    /// All of them, or nothing.
    pub fn remove(&mut self, names: &[u32]) -> Result<(), Gone> {
        let there: BTreeSet<u32> = self.order().into_iter().collect();
        let ordinals: Vec<u32> = names.iter().map(|name| self.ordinal(*name)).collect();
        if ordinals.iter().any(|ordinal| !there.contains(ordinal)) {
            return Err(Gone);
        }
        self.change(|queue| queue.remove(&ordinals));
        Ok(())
    }

    /// `before` is a name as well. `None`: to the end.
    pub fn move_item(&mut self, name: u32, before: Option<u32>) -> Result<(), Gone> {
        let ordinal = self.find(name)?;
        let before = before.map(|before| self.find(before)).transpose()?;
        self.change(|queue| queue.move_item(ordinal, before));
        Ok(())
    }

    pub fn clear(&mut self, rules: ShuffleRules, now: UnixMs) {
        if self.count() > 0 {
            self.replace(Vec::new(), None, self.queue.shuffle(), 0, rules, now);
        }
    }

    pub fn set_shuffle(&mut self, mode: ShuffleMode, rules: ShuffleRules, now: UnixMs) {
        self.change(|queue| {
            queue.restore_rules(rules, now);
            queue.set_shuffle(mode);
        });
    }

    pub fn set_rules(&mut self, rules: ShuffleRules, now: UnixMs) {
        self.change(|queue| queue.set_rules(rules, now));
    }

    pub fn set_repeat(&mut self, mode: RepeatMode) {
        if self.queue.repeat() != mode {
            self.queue.set_repeat(mode);
            self.version += 1;
        }
    }

    /// The revision only counts what really moved: a song that is dropped where it was is no news.
    fn change(&mut self, change: impl FnOnce(&mut Queue)) {
        let before = self.order();
        change(&mut self.queue);
        self.version += 1;
        if self.queue.in_play_order().map(|slot| slot.ordinal).ne(before) {
            self.revision += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_follows_edits_and_moves_even_with_the_same_revision() {
        let mut entries = Entries::default();
        let song = |id| QueueEntry {
            track: TrackId(id),
            album: None,
            artist: None,
            duration_ms: 1_000,
            origin: Default::default(),
            rating: None,
            last_played_at: None,
        };
        entries.append(vec![song(1), song(2), song(3)]);
        let revision = entries.revision();
        assert_eq!(entries.next_but(&[]), Some((1, TrackId(2))));
        assert_eq!(entries.next_but(&[1]), Some((2, TrackId(3))));
        entries.set_repeat(RepeatMode::One);
        assert_eq!(entries.next_but(&[]), Some((0, TrackId(1))));
        entries.set_repeat(RepeatMode::All);
        entries.go_to(1);
        assert_eq!(entries.next_but(&[]), Some((2, TrackId(3))));
        assert!(entries.skip());
        assert_eq!(entries.next_but(&[]), Some((0, TrackId(1))));
        assert_eq!(entries.revision(), revision);
        entries.play_next(vec![song(4)]);
        assert_eq!(entries.next_but(&[]), Some((3, TrackId(4))));
    }
}

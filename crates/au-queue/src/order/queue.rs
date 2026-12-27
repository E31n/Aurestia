//! The queue itself: slots, the order without shuffle and the order that is played.

use au_contracts::engine::{ItemOrigin, QueueEntry, RepeatMode, ShuffleMode, ShuffleRules};
use au_contracts::ids::{TrackId, UnixMs};
use fastrand::Rng;

use crate::history::History;
use crate::shuffle;

/// One entry of the queue with the name it keeps while it lives there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub ordinal: u32,
    pub entry: QueueEntry,
}

/// How the current entry was left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advance {
    /// The song ended on its own.
    Ended,
    /// The listener pressed next.
    Skipped,
}

/// The play queue: its entries, the order without shuffle and the order that is played.
#[derive(Clone, Debug)]
pub struct Queue {
    slots: Vec<Option<Slot>>,
    next_ordinal: u32,
    base: Vec<u32>,
    play: Vec<u32>,
    current: Option<u32>,
    shuffle: ShuffleMode,
    repeat: RepeatMode,
    seed: u64,
    rules: ShuffleRules,
    now: UnixMs,
    history: History,
}

impl Queue {
    /// Builds a queue from `items` and starts at `start`, clamped to the last entry.
    ///
    /// With shuffle on, the starting entry plays first and every other entry follows in an order drawn from `seed`.
    pub fn new(items: Vec<QueueEntry>, start: usize, shuffle: ShuffleMode, repeat: RepeatMode, seed: u64) -> Self {
        Self::with_rules(items, Some(start), shuffle, repeat, seed, ShuffleRules::default(), 0)
    }

    /// When nobody chose a starting song, the draw decides which one plays first.
    pub fn with_rules(
        items: Vec<QueueEntry>,
        start: Option<usize>,
        shuffle: ShuffleMode,
        repeat: RepeatMode,
        seed: u64,
        rules: ShuffleRules,
        now: UnixMs,
    ) -> Self {
        let capacity = items.len();
        let mut slots = Vec::with_capacity(capacity);
        let mut base = Vec::with_capacity(capacity);
        let mut next_ordinal = 0u32;
        for entry in items {
            let ordinal = next_ordinal;
            next_ordinal += 1;
            slots.push(Some(Slot { ordinal, entry }));
            base.push(ordinal);
        }
        let play = base.clone();
        let mut queue = Self {
            slots,
            next_ordinal,
            base,
            play,
            current: None,
            shuffle,
            repeat,
            seed,
            rules,
            now,
            history: History::new(),
        };
        if let Some(start) = start
            && !queue.base.is_empty()
        {
            queue.current = Some(queue.base[start.min(queue.base.len() - 1)]);
        }
        if queue.shuffle_on() {
            queue.shuffle_play(0);
        }
        queue.current = queue.current.or_else(|| queue.play.first().copied());
        queue
    }

    /// The queue that was there before: `base` is [`in_base_order`](Self::in_base_order) and `play` the ordinals of
    /// [`in_play_order`](Self::in_play_order), as they were saved. Every entry keeps its ordinal.
    ///
    /// A shuffled order may omit skipped entries. A damaged order is repaired by dropping
    /// unknown names and appending missing entries. What was heard is forgotten.
    pub fn restore(
        base: Vec<Slot>,
        play: &[u32],
        current: Option<u32>,
        shuffle: ShuffleMode,
        repeat: RepeatMode,
        seed: u64,
    ) -> Self {
        let next_ordinal = base
            .iter()
            .map(|slot| slot.ordinal.saturating_add(1))
            .max()
            .unwrap_or(0);
        let mut slots: Vec<Option<Slot>> = Vec::new();
        slots.resize_with(next_ordinal as usize, || None);
        let mut base_order = Vec::with_capacity(base.len());
        for slot in base {
            if let Some(cell @ None) = slots.get_mut(slot.ordinal as usize) {
                base_order.push(slot.ordinal);
                *cell = Some(slot);
            }
        }
        let mut waits: Vec<bool> = slots.iter().map(Option::is_some).collect();
        let mut play_order = Vec::with_capacity(base_order.len());
        for &ordinal in play {
            if let Some(waits) = waits.get_mut(ordinal as usize)
                && std::mem::take(waits)
            {
                play_order.push(ordinal);
            }
        }
        if shuffle == ShuffleMode::Off || play_order.is_empty() || play_order.len() != play.len() {
            play_order.extend(base_order.iter().copied().filter(|&o| waits[o as usize]));
        }
        let gone = current.is_some_and(|current| !play_order.contains(&current));
        let current = if gone { play_order.first().copied() } else { current };
        Self {
            slots,
            next_ordinal,
            base: base_order,
            play: play_order,
            current,
            shuffle,
            repeat,
            seed,
            rules: ShuffleRules::default(),
            now: 0,
            history: History::new(),
        }
    }

    /// Joining songs changes all occurrences. Splitting off the version being heard changes
    /// just that occurrence. Neither operation changes the order, names or back history.
    pub fn replace_track(&mut self, from: TrackId, to: &QueueEntry, current_only: bool) -> bool {
        let mut changed = false;
        for slot in self.slots.iter_mut().flatten() {
            if slot.entry.track == from && (!current_only || Some(slot.ordinal) == self.current) {
                slot.entry = QueueEntry {
                    origin: slot.entry.origin,
                    ..to.clone()
                };
                changed = true;
            }
        }
        changed
    }

    /// Fill missing durations without changing the order or replacing other per-entry metadata.
    pub fn learn_length(&mut self, track: TrackId, duration_ms: u32) -> bool {
        self.fill_lengths(|id| if id == track { duration_ms } else { 0 })
    }

    /// A metadata refresh can supply lengths for many songs in the same queue.
    pub fn fill_lengths(&mut self, length: impl Fn(TrackId) -> u32) -> bool {
        let mut changed = false;
        for slot in self.slots.iter_mut().flatten() {
            if slot.entry.duration_ms == 0 {
                let duration_ms = length(slot.entry.track);
                if duration_ms > 0 {
                    slot.entry.duration_ms = duration_ms;
                    changed = true;
                }
            }
        }
        changed
    }

    /// The entry that is playing, if any.
    pub fn current(&self) -> Option<&Slot> {
        self.current.and_then(|ordinal| self.slot(ordinal))
    }

    /// Where `current` stands in play order, from 0.
    pub fn place(&self) -> Option<u32> {
        let current = self.current?;
        let index = self.play.iter().position(|&ordinal| ordinal == current)?;
        u32::try_from(index).ok()
    }

    /// What `advance(Advance::Ended)` would move to.
    pub fn peek_next(&self) -> Option<&Slot> {
        let (next, _) = self.next_for(Advance::Ended)?;
        self.slot(next)
    }

    /// Moves past the current entry. Returns the new current entry, or `None` when the queue stops.
    pub fn advance(&mut self, why: Advance) -> Option<&Slot> {
        let (next, cycle) = self.next_for(why)?;
        if let Some(play) = cycle {
            self.play = play;
            self.next_seed();
        }
        if self.current != Some(next) {
            if let Some(old) = self.current {
                self.history.record(old);
            }
            self.current = Some(next);
        }
        self.slot(next)
    }

    /// Goes back to what was heard before, else to the previous entry in play order.
    pub fn previous(&mut self) -> Option<&Slot> {
        while let Some(ordinal) = self.history.pop() {
            if self.play.contains(&ordinal) {
                self.current = Some(ordinal);
                return self.slot(ordinal);
            }
        }
        let current = self.current?;
        let position = self.play.iter().position(|&ordinal| ordinal == current)?;
        let target = if position > 0 {
            self.play[position - 1]
        } else if matches!(self.repeat, RepeatMode::All) {
            *self.play.last()?
        } else {
            return None;
        };
        self.current = Some(target);
        self.slot(target)
    }

    /// Adds `e` as entries the listener chose to hear next, ahead of everything else.
    pub fn play_next(&mut self, e: Vec<QueueEntry>) {
        let added = self.add_entries(e, true);
        if added.is_empty() {
            return;
        }
        if let Some(current) = self.current {
            let at_play = insert_after_user_next(&self.play, &self.slots, current);
            drop(self.play.splice(at_play..at_play, added.iter().copied()));
            let at_base = insert_after_user_next(&self.base, &self.slots, current);
            drop(self.base.splice(at_base..at_base, added.iter().copied()));
        } else {
            if self.base.is_empty() {
                self.base.extend_from_slice(&added);
                self.play.extend_from_slice(&added);
            } else {
                drop(self.base.splice(0..0, added.iter().copied()));
                drop(self.play.splice(0..0, added.iter().copied()));
            }
            self.current = self.play.first().copied();
        }
    }

    /// Adds `e` to the end of the queue.
    pub fn append(&mut self, e: Vec<QueueEntry>) {
        let added = self.add_entries(e, false);
        if added.is_empty() {
            return;
        }
        self.base.extend_from_slice(&added);
        self.play.extend_from_slice(&added);
        if self.current.is_none() {
            self.current = self.play.first().copied();
        }
    }

    /// Removes the named entries. Names that are already gone are ignored.
    pub fn remove(&mut self, ordinals: &[u32]) {
        let old_current = self.current;
        let old_position = old_current.and_then(|current| self.play.iter().position(|&o| o == current));
        for &ordinal in ordinals {
            if let Some(cell) = self.slots.get_mut(ordinal as usize) {
                *cell = None;
            }
        }
        let slots = &self.slots;
        let active = |ordinal: u32| slots.get(ordinal as usize).is_some_and(|cell| cell.is_some());
        let current_removed = old_current.is_some_and(|current| !active(current));
        let next_after = if current_removed {
            old_position.and_then(|position| {
                self.play
                    .iter()
                    .skip(position + 1)
                    .copied()
                    .find(|&ordinal| active(ordinal))
            })
        } else {
            None
        };
        self.base.retain(|&ordinal| active(ordinal));
        self.play.retain(|&ordinal| active(ordinal));
        self.history.retain(active);
        if current_removed {
            self.current = match next_after {
                Some(next) => Some(next),
                None if matches!(self.repeat, RepeatMode::All) => self.play.first().copied(),
                None => None,
            };
        }
    }

    /// Moves `ordinal` before `before`, or to the end when `before` is `None`.
    pub fn move_item(&mut self, ordinal: u32, before: Option<u32>) {
        if !self.is_active(ordinal) {
            return;
        }
        if let Some(target) = before
            && (target == ordinal || !self.is_active(target))
        {
            return;
        }
        if self.shuffle_on() {
            move_in(&mut self.play, ordinal, before);
        } else {
            move_in(&mut self.base, ordinal, before);
            self.play.clone_from(&self.base);
        }
    }

    /// Makes `ordinal` current. Unknown names change nothing.
    pub fn jump(&mut self, ordinal: u32) {
        if !self.play.contains(&ordinal) || self.current == Some(ordinal) {
            return;
        }
        if let Some(old) = self.current {
            self.history.record(old);
        }
        self.current = Some(ordinal);
    }

    /// Changes shuffle. Turning it on keeps the current entry first; turning it off returns to the base order.
    pub fn set_shuffle(&mut self, mode: ShuffleMode) {
        if self.shuffle == mode {
            return;
        }
        let was_on = self.shuffle_on();
        self.shuffle = mode;
        if self.shuffle_on() {
            let keep = if was_on { self.place().unwrap_or(0) as usize } else { 0 };
            self.shuffle_play(keep);
        } else {
            self.play.clone_from(&self.base);
        }
    }

    /// Change only the part still to come. Draw from the base so relaxing a rule brings songs back.
    pub fn set_rules(&mut self, rules: ShuffleRules, now: UnixMs) {
        let changed = rules != self.rules;
        self.restore_rules(rules, now);
        if changed && self.shuffle_on() {
            self.shuffle_play(self.place().unwrap_or(0) as usize);
        }
    }

    /// Supply the settings for the next draw without changing a saved play order.
    pub fn restore_rules(&mut self, rules: ShuffleRules, now: UnixMs) {
        self.rules = rules;
        self.now = now;
    }

    /// Changes repeat.
    pub fn set_repeat(&mut self, mode: RepeatMode) {
        self.repeat = mode;
    }

    /// Every entry in the order it is played.
    pub fn in_play_order(&self) -> impl ExactSizeIterator<Item = &Slot> {
        InOrder {
            ordinals: self.play.iter(),
            slots: &self.slots,
        }
    }

    /// Every entry in the order without shuffle.
    pub fn in_base_order(&self) -> impl ExactSizeIterator<Item = &Slot> {
        InOrder {
            ordinals: self.base.iter(),
            slots: &self.slots,
        }
    }

    pub fn shuffle(&self) -> ShuffleMode {
        self.shuffle
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    fn slot(&self, ordinal: u32) -> Option<&Slot> {
        self.slots.get(ordinal as usize).and_then(|cell| cell.as_ref())
    }

    fn is_active(&self, ordinal: u32) -> bool {
        self.slot(ordinal).is_some()
    }

    // A preview computes the same cycle without consuming the seed. Only advance installs it.
    fn next_for(&self, why: Advance) -> Option<(u32, Option<Vec<u32>>)> {
        let current = self.current?;
        if why == Advance::Ended && self.repeat == RepeatMode::One {
            return Some((current, None));
        }
        let position = self.play.iter().position(|&ordinal| ordinal == current)?;
        if let Some(&next) = self.play.get(position + 1) {
            return Some((next, None));
        }
        if self.repeat != RepeatMode::All {
            return None;
        }
        if !self.shuffle_on() {
            return Some((*self.play.first()?, None));
        }
        let items: Vec<_> = self.in_base_order().map(|slot| slot.entry.clone()).collect();
        let mut draw = shuffle::order(&items, self.shuffle, &self.rules, self.now, self.seed);
        let last = self.slot(current)?.entry.track;
        if items[*draw.first()?].track == last || draw.iter().map(|&i| self.base[i]).eq(self.play.iter().copied()) {
            // Rotate whole albums only. With just one album there may be no other legal start.
            let mut alternatives = (1..draw.len()).filter(|&at| {
                let song = &items[draw[at]];
                song.track != last
                    && (self.shuffle != ShuffleMode::Albums
                        || song.album.is_none()
                        || song.album != items[draw[at - 1]].album)
            });
            if let Some(at) = alternatives.next() {
                let start = if Some(&self.base[draw[at]]) == self.play.first() {
                    alternatives.next().unwrap_or(at)
                } else {
                    at
                };
                draw.rotate_left(start);
            }
        }
        let play: Vec<_> = draw.into_iter().map(|i| self.base[i]).collect();
        Some((*play.first()?, Some(play)))
    }

    fn shuffle_on(&self) -> bool {
        self.shuffle != ShuffleMode::Off
    }

    fn next_seed(&mut self) {
        self.seed = Rng::with_seed(self.seed).u64(..);
    }

    fn shuffle_play(&mut self, keep: usize) {
        let mut heard = vec![false; self.slots.len()];
        for &ordinal in &self.play[..keep] {
            heard[ordinal as usize] = true;
        }
        let mut ordinals = Vec::with_capacity(self.base.len() - keep);
        let mut items = Vec::with_capacity(ordinals.capacity());
        let mut first = None;
        for slot in self.in_base_order() {
            if heard[slot.ordinal as usize] {
                continue;
            }
            if Some(slot.ordinal) == self.current {
                first = Some(items.len());
            }
            ordinals.push(slot.ordinal);
            items.push(slot.entry.clone());
        }
        self.play.truncate(keep);
        // The fallback belongs to the whole queue. If only earlier songs qualify, the
        // current song is the end of this cycle.
        if keep > 0
            && !items.iter().any(|item| shuffle::eligible(item, &self.rules))
            && self
                .in_play_order()
                .any(|slot| shuffle::eligible(&slot.entry, &self.rules))
        {
            self.play.extend(self.current);
            return;
        }
        let draw = shuffle::order_from(&items, self.shuffle, &self.rules, self.now, self.seed, first);
        self.play.extend(draw.into_iter().map(|i| ordinals[i]));
        self.next_seed();
    }

    fn add_entries(&mut self, entries: Vec<QueueEntry>, user_next: bool) -> Vec<u32> {
        let mut added = Vec::with_capacity(entries.len());
        for mut entry in entries {
            if user_next {
                entry.origin = ItemOrigin::UserNext;
            }
            let ordinal = self.next_ordinal;
            self.next_ordinal += 1;
            self.slots.push(Some(Slot { ordinal, entry }));
            added.push(ordinal);
        }
        added
    }
}

struct InOrder<'a> {
    ordinals: std::slice::Iter<'a, u32>,
    slots: &'a [Option<Slot>],
}

impl<'a> Iterator for InOrder<'a> {
    type Item = &'a Slot;

    fn next(&mut self) -> Option<Self::Item> {
        let slots = self.slots;
        self.ordinals
            .by_ref()
            .find_map(|&ordinal| slots.get(ordinal as usize).and_then(|cell| cell.as_ref()))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.ordinals.len();
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for InOrder<'_> {}

fn insert_after_user_next(order: &[u32], slots: &[Option<Slot>], current: u32) -> usize {
    let after = order
        .iter()
        .position(|&ordinal| ordinal == current)
        .map_or(order.len(), |position| position + 1);
    let mut insert = after;
    while let Some(&ordinal) = order.get(insert) {
        let user_next = slots
            .get(ordinal as usize)
            .and_then(|cell| cell.as_ref())
            .is_some_and(|slot| slot.entry.origin == ItemOrigin::UserNext);
        if !user_next {
            break;
        }
        insert += 1;
    }
    insert
}

fn move_in(order: &mut Vec<u32>, ordinal: u32, before: Option<u32>) {
    let Some(from) = order.iter().position(|&o| o == ordinal) else {
        return;
    };
    let item = order.remove(from);
    let to = before.and_then(|target| order.iter().position(|&o| o == target));
    order.insert(to.unwrap_or(order.len()), item);
}

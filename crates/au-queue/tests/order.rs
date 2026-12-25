//! The queue does what people expect with next, previous, shuffle and play next.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::{BTreeMap, BTreeSet};

use au_contracts::engine::{ItemOrigin, QueueEntry, RepeatMode, ShuffleMode, ShuffleRules};
use au_contracts::ids::{AlbumId, ArtistId, TrackId};
use au_queue::order::{Advance, Queue, Slot};
use au_queue::shuffle::{order, order_from};
use fastrand::Rng;
use proptest::prelude::*;

fn row(id: i64) -> QueueEntry {
    QueueEntry {
        track: TrackId(id),
        album: Some(AlbumId(id / 10)),
        artist: Some(ArtistId(id % 3)),
        duration_ms: 120_000,
        origin: ItemOrigin::Context,
        rating: None,
        last_played_at: None,
    }
}

fn rows(ids: &[i64]) -> Vec<QueueEntry> {
    ids.iter().copied().map(row).collect()
}

fn tracks(queue: &Queue) -> Vec<i64> {
    queue.in_play_order().map(|slot| slot.entry.track.0).collect()
}

fn slot_key(slot: Option<&Slot>) -> Option<(u32, QueueEntry)> {
    slot.map(|slot| (slot.ordinal, slot.entry.clone()))
}

/// Slow, obvious queue written directly with two lists of slots.
#[derive(Clone, Debug)]
struct Model {
    base: Vec<Slot>,
    play: Vec<Slot>,
    current: Option<u32>,
    repeat: RepeatMode,
    shuffle: ShuffleMode,
    history: Vec<u32>,
    next_ordinal: u32,
    seed: u64,
}

impl Model {
    fn new(items: Vec<QueueEntry>, start: usize, shuffle: ShuffleMode, repeat: RepeatMode, seed: u64) -> Self {
        let mut base = Vec::with_capacity(items.len());
        let mut next_ordinal = 0u32;
        for entry in items {
            let ordinal = next_ordinal;
            next_ordinal += 1;
            base.push(Slot { ordinal, entry });
        }
        let play = base.clone();
        let mut model = Self {
            base,
            play,
            current: None,
            repeat,
            shuffle,
            history: Vec::new(),
            next_ordinal,
            seed,
        };
        if !model.base.is_empty() {
            let start = start.min(model.base.len() - 1);
            model.current = Some(model.base[start].ordinal);
        }
        if shuffle != ShuffleMode::Off {
            model.shuffle_play(0);
        }
        model
    }

    fn slot(&self, ordinal: u32) -> Option<&Slot> {
        self.play.iter().find(|slot| slot.ordinal == ordinal)
    }

    fn current_slot(&self) -> Option<Slot> {
        self.current.and_then(|ordinal| self.slot(ordinal)).cloned()
    }

    // The shuffle tests specify the pure draw. Here model how it is applied to named slots.
    fn shuffle_play(&mut self, keep: usize) {
        let pool: Vec<_> = self
            .base
            .iter()
            .filter(|slot| !self.play[..keep].contains(slot))
            .cloned()
            .collect();
        let items: Vec<_> = pool.iter().map(|slot| slot.entry.clone()).collect();
        let first = pool.iter().position(|slot| Some(slot.ordinal) == self.current);
        let indices = order_from(&items, self.shuffle, &ShuffleRules::default(), 0, self.seed, first);
        self.play.truncate(keep);
        self.play.extend(indices.into_iter().map(|i| pool[i].clone()));
        self.seed = Rng::with_seed(self.seed).u64(..);
    }

    fn set_shuffle(&mut self, mode: ShuffleMode) {
        if self.shuffle == mode {
            return;
        }
        let previous = std::mem::replace(&mut self.shuffle, mode);
        if mode == ShuffleMode::Off {
            self.play = self.base.clone();
        } else {
            let place = self.play.iter().position(|slot| Some(slot.ordinal) == self.current);
            self.shuffle_play(if previous == ShuffleMode::Off {
                0
            } else {
                place.unwrap_or(0)
            });
        }
    }

    fn set_repeat(&mut self, mode: RepeatMode) {
        self.repeat = mode;
    }

    fn next_for(&mut self, why: Advance) -> Option<u32> {
        let current = self.current?;
        if why == Advance::Ended && self.repeat == RepeatMode::One {
            return Some(current);
        }
        let position = self.play.iter().position(|slot| slot.ordinal == current)?;
        if let Some(slot) = self.play.get(position + 1) {
            return Some(slot.ordinal);
        }
        if self.repeat != RepeatMode::All {
            return None;
        }
        if self.shuffle != ShuffleMode::Off {
            let items: Vec<_> = self.base.iter().map(|slot| slot.entry.clone()).collect();
            let draw = order(&items, self.shuffle, &ShuffleRules::default(), 0, self.seed);
            self.seed = Rng::with_seed(self.seed).u64(..);
            let mut cycle: Vec<_> = draw.into_iter().map(|i| self.base[i].clone()).collect();
            let last = self.play.last()?.entry.track;
            if cycle == self.play || cycle.first()?.entry.track == last {
                let mut start = None;
                for i in 1..cycle.len() {
                    let song = &cycle[i].entry;
                    let same_album = song.album.is_some() && song.album == cycle[i - 1].entry.album;
                    if song.track != last && !(self.shuffle == ShuffleMode::Albums && same_album) {
                        start = Some(i);
                        if cycle[i] != self.play[0] {
                            break;
                        }
                    }
                }
                if let Some(i) = start {
                    cycle.rotate_left(i);
                }
            }
            self.play = cycle;
        }
        self.play.first().map(|slot| slot.ordinal)
    }

    fn peek(&self) -> Option<(u32, QueueEntry)> {
        self.clone().advance(Advance::Ended)
    }

    fn advance(&mut self, why: Advance) -> Option<(u32, QueueEntry)> {
        let next = self.next_for(why)?;
        if self.current != Some(next) {
            if let Some(old) = self.current {
                self.history.push(old);
            }
            self.current = Some(next);
        }
        self.slot(next).map(|slot| (slot.ordinal, slot.entry.clone()))
    }

    fn previous(&mut self) -> Option<(u32, QueueEntry)> {
        while let Some(candidate) = self.history.pop() {
            if self.slot(candidate).is_some() {
                self.current = Some(candidate);
                return self.slot(candidate).map(|slot| (slot.ordinal, slot.entry.clone()));
            }
        }
        let current = self.current?;
        let position = self.play.iter().position(|slot| slot.ordinal == current)?;
        let target = if position > 0 {
            self.play[position - 1].ordinal
        } else if self.repeat == RepeatMode::All {
            self.play.last()?.ordinal
        } else {
            return None;
        };
        self.current = Some(target);
        self.slot(target).map(|slot| (slot.ordinal, slot.entry.clone()))
    }

    fn play_next(&mut self, entries: Vec<QueueEntry>) {
        if entries.is_empty() {
            return;
        }
        let mut added = Vec::with_capacity(entries.len());
        for mut entry in entries {
            entry.origin = ItemOrigin::UserNext;
            let ordinal = self.next_ordinal;
            self.next_ordinal += 1;
            added.push(Slot { ordinal, entry });
        }
        if let Some(current) = self.current {
            let at_play = after_user_next(&self.play, current);
            drop(self.play.splice(at_play..at_play, added.iter().cloned()));
            let at_base = after_user_next(&self.base, current);
            drop(self.base.splice(at_base..at_base, added.iter().cloned()));
        } else {
            if self.base.is_empty() {
                self.base.extend(added.iter().cloned());
                self.play.extend(added);
            } else {
                drop(self.base.splice(0..0, added.iter().cloned()));
                drop(self.play.splice(0..0, added));
            }
            self.current = self.play.first().map(|slot| slot.ordinal);
        }
    }

    fn append(&mut self, entries: Vec<QueueEntry>) {
        if entries.is_empty() {
            return;
        }
        let mut added = Vec::with_capacity(entries.len());
        for entry in entries {
            let ordinal = self.next_ordinal;
            self.next_ordinal += 1;
            added.push(Slot { ordinal, entry });
        }
        self.base.extend(added.iter().cloned());
        self.play.extend(added);
        if self.current.is_none() {
            self.current = self.play.first().map(|slot| slot.ordinal);
        }
    }

    fn remove(&mut self, ordinals: &[u32]) {
        let old_current = self.current;
        let old_position = old_current.and_then(|current| self.play.iter().position(|slot| slot.ordinal == current));
        let current_removed = old_current.is_some_and(|current| ordinals.contains(&current));
        let next_after = if current_removed {
            old_position.and_then(|position| {
                self.play[position + 1..]
                    .iter()
                    .find(|slot| !ordinals.contains(&slot.ordinal))
                    .map(|slot| slot.ordinal)
            })
        } else {
            None
        };
        self.base.retain(|slot| !ordinals.contains(&slot.ordinal));
        self.play.retain(|slot| !ordinals.contains(&slot.ordinal));
        self.history.retain(|ordinal| !ordinals.contains(ordinal));
        if current_removed {
            self.current = match next_after {
                Some(next) => Some(next),
                None if self.repeat == RepeatMode::All => self.play.first().map(|slot| slot.ordinal),
                None => None,
            };
        }
    }

    fn move_item(&mut self, ordinal: u32, before: Option<u32>) {
        if self.slot(ordinal).is_none() {
            return;
        }
        if let Some(target) = before
            && (target == ordinal || self.slot(target).is_none())
        {
            return;
        }
        if self.shuffle != ShuffleMode::Off {
            move_in(&mut self.play, ordinal, before);
        } else {
            move_in(&mut self.base, ordinal, before);
            self.play = self.base.clone();
        }
    }

    fn jump(&mut self, ordinal: u32) {
        if self.slot(ordinal).is_none() || self.current == Some(ordinal) {
            return;
        }
        if let Some(old) = self.current {
            self.history.push(old);
        }
        self.current = Some(ordinal);
    }
}

fn after_user_next(order: &[Slot], current: u32) -> usize {
    let after = order
        .iter()
        .position(|slot| slot.ordinal == current)
        .map_or(order.len(), |position| position + 1);
    let mut insert = after;
    while let Some(slot) = order.get(insert) {
        if slot.entry.origin != ItemOrigin::UserNext {
            break;
        }
        insert += 1;
    }
    insert
}

fn move_in(order: &mut Vec<Slot>, ordinal: u32, before: Option<u32>) {
    let Some(from) = order.iter().position(|slot| slot.ordinal == ordinal) else {
        return;
    };
    let slot = order.remove(from);
    let to = before
        .and_then(|target| order.iter().position(|slot| slot.ordinal == target))
        .unwrap_or(order.len());
    order.insert(to, slot);
}

fn assert_same(queue: &Queue, model: &Model) {
    let queue_order: Vec<Slot> = queue.in_play_order().cloned().collect();
    assert_eq!(queue_order, model.play, "play order differs");
    assert_eq!(queue.current().cloned(), model.current_slot(), "current differs");
    let model_place = model
        .current
        .and_then(|current| model.play.iter().position(|slot| slot.ordinal == current))
        .map(|index| index as u32);
    assert_eq!(queue.place(), model_place, "place differs");
    assert_eq!(slot_key(queue.peek_next()), model.peek(), "peek_next differs");
}

#[derive(Clone, Debug)]
enum Op {
    Advance(Advance),
    Previous,
    PlayNext(Vec<i64>),
    Append(Vec<i64>),
    Remove(Vec<u32>),
    Move { ordinal: u32, before: Option<u32> },
    Jump(u32),
    SetShuffle(ShuffleMode),
    SetRepeat(RepeatMode),
}

fn shuffle_mode() -> impl Strategy<Value = ShuffleMode> {
    prop_oneof![
        Just(ShuffleMode::Off),
        Just(ShuffleMode::Tracks),
        Just(ShuffleMode::Albums),
        Just(ShuffleMode::Smart),
    ]
}

fn repeat_mode() -> impl Strategy<Value = RepeatMode> {
    prop_oneof![Just(RepeatMode::Off), Just(RepeatMode::All), Just(RepeatMode::One)]
}

fn operation() -> impl Strategy<Value = Op> {
    prop_oneof![
        Just(Op::Advance(Advance::Ended)),
        Just(Op::Advance(Advance::Skipped)),
        Just(Op::Previous),
        prop::collection::vec(0i64..16, 0usize..=2).prop_map(Op::PlayNext),
        prop::collection::vec(0i64..16, 0usize..=2).prop_map(Op::Append),
        prop::collection::vec(0u32..64, 0usize..=3).prop_map(Op::Remove),
        (0u32..64, prop::option::of(0u32..64)).prop_map(|(ordinal, before)| Op::Move { ordinal, before }),
        (0u32..64).prop_map(Op::Jump),
        shuffle_mode().prop_map(Op::SetShuffle),
        repeat_mode().prop_map(Op::SetRepeat),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 10_000,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn peek_equals_advance(
        item_ids in prop::collection::vec(0i64..16, 0usize..=10),
        start in 0usize..16,
        shuffle in shuffle_mode(),
        repeat in repeat_mode(),
        seed in any::<u64>(),
        ops in prop::collection::vec(operation(), 0usize..=24),
    ) {
        let items = rows(&item_ids);
        let mut queue = Queue::new(items.clone(), start, shuffle, repeat, seed);
        let mut model = Model::new(items, start, shuffle, repeat, seed);
        assert_same(&queue, &model);

        for (step, op) in ops.into_iter().enumerate() {
            let context = format!("step {step}: {op:?}");
            match op {
                Op::Advance(why) => {
                    let peek = slot_key(queue.peek_next());
                    let repeat_before = model.repeat;
                    let got = slot_key(queue.advance(why));
                    let expected = model.advance(why);
                    assert_eq!(got, expected, "{context}: advance follows the model");
                    if why == Advance::Ended || repeat_before != RepeatMode::One {
                        assert_eq!(got, peek, "{context}: peek_next must equal advance");
                    }
                }
                Op::Previous => {
                    let got = slot_key(queue.previous());
                    let expected = model.previous();
                    assert_eq!(got, expected, "{context}: previous follows the model");
                }
                Op::PlayNext(ids) => {
                    let entries = rows(&ids);
                    queue.play_next(entries.clone());
                    model.play_next(entries);
                }
                Op::Append(ids) => {
                    let entries = rows(&ids);
                    queue.append(entries.clone());
                    model.append(entries);
                }
                Op::Remove(ordinals) => {
                    queue.remove(&ordinals);
                    model.remove(&ordinals);
                }
                Op::Move { ordinal, before } => {
                    queue.move_item(ordinal, before);
                    model.move_item(ordinal, before);
                }
                Op::Jump(ordinal) => {
                    queue.jump(ordinal);
                    model.jump(ordinal);
                }
                Op::SetShuffle(mode) => {
                    queue.set_shuffle(mode);
                    model.set_shuffle(mode);
                }
                Op::SetRepeat(mode) => {
                    queue.set_repeat(mode);
                    model.set_repeat(mode);
                }
            }
            assert_same(&queue, &model);
        }

        let mut again = back_again(&queue, seed);
        model.history.clear();
        model.seed = seed;
        assert_same(&again, &model);
        assert_eq!((again.shuffle(), again.repeat()), (queue.shuffle(), queue.repeat()));
        let known = again.in_base_order().map(|slot| slot.ordinal).max();
        again.append(rows(&[99]));
        let new = again.in_base_order().last().expect("the new one").ordinal;
        assert!(known.is_none_or(|known| known < new), "no name is used twice");
        again.set_shuffle(ShuffleMode::Off);
        assert!(again.in_play_order().eq(again.in_base_order()));
        assert!(again.in_base_order().take(model.base.len()).eq(&model.base));
    }
}

/// The queue after it was saved and brought back.
fn back_again(queue: &Queue, seed: u64) -> Queue {
    let play: Vec<u32> = queue.in_play_order().map(|slot| slot.ordinal).collect();
    let current = queue.current().map(|slot| slot.ordinal);
    let base = queue.in_base_order().cloned().collect();
    Queue::restore(base, &play, current, queue.shuffle(), queue.repeat(), seed)
}

#[test]
fn damaged_queue_is_put_right() {
    let slot = |(ordinal, id)| Slot {
        ordinal,
        entry: row(id),
    };
    // One song was deleted meanwhile, one ordinal is there twice, and nothing says when 7 plays.
    let base: Vec<Slot> = [(4, 14), (2, 12), (7, 17), (2, 13)].map(slot).to_vec();
    let mut queue = Queue::restore(base, &[2, 9, 4, 2], Some(9), ShuffleMode::Tracks, RepeatMode::All, 1);
    assert_eq!(tracks(&queue), [12, 14, 17]);
    assert_eq!(queue.current().map(|slot| slot.ordinal), Some(2), "9 is gone");
    queue.append(rows(&[18]));
    assert_eq!(
        queue.in_base_order().map(|slot| slot.ordinal).collect::<Vec<_>>(),
        [4, 2, 7, 8]
    );

    let empty = Queue::restore(Vec::new(), &[3], Some(3), ShuffleMode::Off, RepeatMode::Off, 1);
    assert_eq!((empty.current(), empty.in_play_order().len()), (None, 0));
}

#[test]
fn shuffle_keeps_current_and_plays_all_once() {
    for mode in [ShuffleMode::Tracks, ShuffleMode::Albums, ShuffleMode::Smart] {
        let mut queue = Queue::new(rows(&[0, 1, 2, 3, 4, 5, 6, 7]), 3, mode, RepeatMode::Off, 99);
        let first = queue.current().expect("current");
        assert_eq!(first.entry.track.0, 3, "{mode:?}: keeps the current entry");
        assert_eq!(queue.place(), Some(0), "{mode:?}: current comes first");

        let mut heard = vec![first.ordinal];
        while let Some(slot) = queue.advance(Advance::Ended) {
            heard.push(slot.ordinal);
        }
        assert_eq!(heard.len(), 8, "{mode:?}: plays every entry once");
        heard.sort_unstable();
        heard.dedup();
        assert_eq!(heard, (0..8).collect::<Vec<u32>>(), "{mode:?}: every entry, none twice");
        assert!(queue.peek_next().is_none(), "{mode:?}: queue ends");
    }

    // Turning shuffle on keeps what is playing and still visits every entry once.
    let mut queue = Queue::new(rows(&[0, 1, 2, 3, 4, 5, 6]), 0, ShuffleMode::Off, RepeatMode::Off, 7);
    queue.advance(Advance::Ended);
    queue.advance(Advance::Ended);
    let current = queue.current().expect("current").ordinal;
    assert_eq!(queue.current().expect("current").entry.track.0, 2);
    queue.set_shuffle(ShuffleMode::Tracks);
    assert_eq!(queue.current().expect("current").ordinal, current);
    let mut heard = vec![current];
    while let Some(slot) = queue.advance(Advance::Ended) {
        heard.push(slot.ordinal);
    }
    heard.sort_unstable();
    heard.dedup();
    assert_eq!(heard, (0..7).collect::<Vec<u32>>());
}

#[test]
fn unshuffle_returns_to_original_order() {
    let original = vec![0i64, 1, 2, 3, 4, 5];
    let mut queue = Queue::new(rows(&original), 1, ShuffleMode::Tracks, RepeatMode::Off, 1234);
    queue.advance(Advance::Ended);
    queue.advance(Advance::Ended);
    let current = queue.current().expect("current").clone();
    assert_ne!(current.entry.track.0, 1);

    queue.set_shuffle(ShuffleMode::Off);
    assert_eq!(queue.current().expect("current"), &current);
    assert_eq!(tracks(&queue), original);
    let expected_place = original
        .iter()
        .position(|&id| id == current.entry.track.0)
        .expect("track in original order") as u32;
    assert_eq!(queue.place(), Some(expected_place));

    let expected_next = if (current.entry.track.0 as usize) + 1 < original.len() {
        Some(current.entry.track.0 + 1)
    } else {
        None
    };
    assert_eq!(queue.peek_next().map(|slot| slot.entry.track.0), expected_next);
    if let Some(expected) = expected_next {
        assert_eq!(
            queue.advance(Advance::Ended).map(|slot| slot.entry.track.0),
            Some(expected)
        );
    }
}

#[test]
fn play_next_order() {
    let mut queue = Queue::new(rows(&[0, 1, 2, 3]), 0, ShuffleMode::Off, RepeatMode::Off, 5);
    queue.play_next(rows(&[10]));
    queue.play_next(rows(&[11, 12]));
    assert_eq!(tracks(&queue), vec![0, 10, 11, 12, 1, 2, 3]);
    assert_eq!(queue.peek_next().map(|slot| slot.entry.track.0), Some(10));
    assert_eq!(queue.advance(Advance::Ended).map(|slot| slot.entry.track.0), Some(10));
    assert_eq!(queue.advance(Advance::Ended).map(|slot| slot.entry.track.0), Some(11));
    assert_eq!(queue.advance(Advance::Ended).map(|slot| slot.entry.track.0), Some(12));
    assert_eq!(queue.advance(Advance::Ended).map(|slot| slot.entry.track.0), Some(1));
    assert!(
        queue
            .in_play_order()
            .all(|slot| slot.ordinal < 4 || slot.entry.origin == ItemOrigin::UserNext)
    );

    let mut queue = Queue::new(
        rows(&[0, 1, 2, 3, 4, 5, 6]),
        4,
        ShuffleMode::Tracks,
        RepeatMode::Off,
        77,
    );
    assert_eq!(queue.current().expect("current").entry.track.0, 4);
    queue.play_next(rows(&[20]));
    queue.play_next(rows(&[21]));
    queue.play_next(rows(&[22, 23]));
    let order = tracks(&queue);
    assert_eq!(order.len(), 11);
    assert_eq!(&order[..5], &[4, 20, 21, 22, 23]);
    let mut heard = vec![4];
    while let Some(slot) = queue.advance(Advance::Ended) {
        heard.push(slot.entry.track.0);
    }
    assert_eq!(heard, order);
    let mut rest = heard[5..].to_vec();
    rest.sort_unstable();
    assert_eq!(rest, vec![0, 1, 2, 3, 5, 6]);
}

#[test]
fn repeat_one_only_on_end() {
    let mut queue = Queue::new(rows(&[0, 1, 2]), 0, ShuffleMode::Off, RepeatMode::One, 1);
    let first = queue.current().expect("current").clone();
    assert_eq!(first.entry.track.0, 0);
    assert_eq!(queue.peek_next(), Some(&first));
    assert_eq!(queue.advance(Advance::Ended), Some(&first));
    assert_eq!(queue.current(), Some(&first));
    assert_eq!(queue.place(), Some(0));
    assert_eq!(queue.previous(), None);

    let second = queue.advance(Advance::Skipped).expect("moves on").clone();
    assert_eq!(second.entry.track.0, 1);
    assert_eq!(queue.peek_next(), Some(&second));
    assert_eq!(queue.advance(Advance::Ended), Some(&second));
    let third = queue.advance(Advance::Skipped).expect("moves on").clone();
    assert_eq!(third.entry.track.0, 2);
    assert_eq!(queue.advance(Advance::Ended), Some(&third));
    assert_eq!(queue.advance(Advance::Skipped), None);
    assert_eq!(queue.current(), Some(&third));

    queue.set_repeat(RepeatMode::All);
    assert_eq!(queue.advance(Advance::Ended).map(|slot| slot.entry.track.0), Some(0));
    queue.set_repeat(RepeatMode::One);
    assert_eq!(queue.advance(Advance::Ended).map(|slot| slot.entry.track.0), Some(0));
    assert_eq!(queue.advance(Advance::Skipped).map(|slot| slot.entry.track.0), Some(1));
}

#[test]
fn previous_uses_history() {
    let mut queue = Queue::new(rows(&[0, 1, 2, 3, 4]), 0, ShuffleMode::Off, RepeatMode::Off, 2);
    let start = queue.current().expect("current").ordinal;
    let jump_to = queue.in_play_order().nth(3).expect("track 3").ordinal;
    queue.jump(jump_to);
    assert_eq!(queue.current().expect("current").entry.track.0, 3);
    let back = queue.previous().expect("goes back").clone();
    assert_eq!(back.ordinal, start);
    assert_eq!(back.entry.track.0, 0, "what was heard, not the play-order neighbour");
    assert_eq!(queue.previous(), None);

    let mut queue = Queue::new(rows(&[0, 1, 2, 3, 4]), 0, ShuffleMode::Off, RepeatMode::Off, 2);
    queue.advance(Advance::Ended);
    queue.advance(Advance::Ended);
    let heard_last = queue.current().expect("current").clone();
    let jump_to = queue.in_play_order().nth(4).expect("track 4").ordinal;
    queue.jump(jump_to);
    assert_eq!(queue.current().expect("current").entry.track.0, 4);
    let back = queue.previous().expect("goes back").clone();
    assert_eq!(back.ordinal, heard_last.ordinal);
    assert_eq!(back.entry.track.0, 2);
    assert_eq!(queue.previous().map(|slot| slot.entry.track.0), Some(1));
    assert_eq!(queue.previous().map(|slot| slot.entry.track.0), Some(0));
    assert_eq!(queue.previous(), None);

    let mut queue = Queue::new(rows(&[0, 1, 2]), 0, ShuffleMode::Off, RepeatMode::Off, 2);
    queue.advance(Advance::Ended);
    let gone = queue.in_play_order().next().expect("track 0").ordinal;
    queue.remove(&[gone]);
    assert_eq!(queue.previous(), None);
}

#[test]
fn removing_current_moves_on() {
    let mut queue = Queue::new(rows(&[0, 1, 2, 3]), 1, ShuffleMode::Off, RepeatMode::Off, 3);
    let current = queue.current().expect("current").clone();
    assert_eq!(current.entry.track.0, 1);
    queue.remove(&[current.ordinal]);
    assert_eq!(queue.current().expect("moves on").entry.track.0, 2);
    assert_eq!(queue.place(), Some(1));
    assert_eq!(tracks(&queue), vec![0, 2, 3]);

    let mut queue = Queue::new(rows(&[0, 1, 2, 3]), 1, ShuffleMode::Off, RepeatMode::Off, 3);
    let current = queue.current().expect("current").clone();
    let after = queue.in_play_order().nth(2).expect("track 2").ordinal;
    queue.remove(&[current.ordinal, after]);
    assert_eq!(queue.current().expect("moves on").entry.track.0, 3);

    let mut queue = Queue::new(rows(&[0, 1, 2]), 1, ShuffleMode::Off, RepeatMode::Off, 3);
    let current = queue.current().expect("current").ordinal;
    let other = queue.in_play_order().next().expect("track 0").ordinal;
    queue.remove(&[other]);
    assert_eq!(queue.current().expect("still current").ordinal, current);
    assert_eq!(tracks(&queue), vec![1, 2]);
    assert_eq!(queue.place(), Some(0));

    let mut queue = Queue::new(rows(&[0, 1, 2]), 2, ShuffleMode::Off, RepeatMode::Off, 3);
    let current = queue.current().expect("current").clone();
    queue.remove(&[current.ordinal]);
    assert_eq!(queue.current(), None);
    assert_eq!(queue.place(), None);
    assert_eq!(tracks(&queue), vec![0, 1]);

    let mut queue = Queue::new(rows(&[0, 1, 2]), 2, ShuffleMode::Off, RepeatMode::All, 3);
    let current = queue.current().expect("current").clone();
    queue.remove(&[current.ordinal]);
    assert_eq!(queue.current().expect("wraps").entry.track.0, 0);
}

fn active_ordinals(queue: &Queue) -> BTreeSet<u32> {
    queue.in_play_order().map(|slot| slot.ordinal).collect()
}

fn note_new(queue: &Queue, before: &BTreeSet<u32>, known: &mut BTreeMap<u32, QueueEntry>, ever: &mut BTreeSet<u32>) {
    for slot in queue.in_play_order() {
        if !before.contains(&slot.ordinal) {
            assert!(
                ever.insert(slot.ordinal),
                "ordinal {} was handed out twice",
                slot.ordinal
            );
            assert!(
                known.insert(slot.ordinal, slot.entry.clone()).is_none(),
                "ordinal {} names two entries",
                slot.ordinal
            );
        }
    }
}

fn check_slots(queue: &Queue, known: &BTreeMap<u32, QueueEntry>) {
    for slot in queue.in_play_order() {
        assert_eq!(
            known.get(&slot.ordinal),
            Some(&slot.entry),
            "ordinal {} no longer names the same entry",
            slot.ordinal
        );
    }
}

#[test]
fn ordinals_are_names() {
    let mut queue = Queue::new(rows(&[0, 1, 2, 3]), 2, ShuffleMode::Off, RepeatMode::Off, 5);
    let mut known = BTreeMap::new();
    let mut ever = BTreeSet::new();
    note_new(&queue, &BTreeSet::new(), &mut known, &mut ever);
    assert_eq!(known.len(), 4);

    let before = active_ordinals(&queue);
    queue.append(rows(&[4, 5]));
    note_new(&queue, &before, &mut known, &mut ever);
    let before = active_ordinals(&queue);
    queue.play_next(rows(&[6]));
    note_new(&queue, &before, &mut known, &mut ever);
    check_slots(&queue, &known);
    assert_eq!(known.len(), 7);

    let current = queue.current().expect("current").ordinal;
    let target = queue.in_play_order().nth(4).expect("target").ordinal;
    queue.move_item(current, Some(target));
    check_slots(&queue, &known);
    queue.set_shuffle(ShuffleMode::Tracks);
    check_slots(&queue, &known);
    let first = queue.in_play_order().next().expect("first").ordinal;
    queue.move_item(first, None);
    check_slots(&queue, &known);

    let gone = queue.in_play_order().next().expect("gone").ordinal;
    queue.remove(&[gone]);
    check_slots(&queue, &known);
    let remaining: Vec<Slot> = queue.in_play_order().cloned().collect();
    assert_eq!(queue.in_play_order().len(), remaining.len());
    let active = remaining.first().expect("slot").ordinal;
    let before_current = queue.current().cloned();
    let before_place = queue.place();
    queue.remove(&[gone]);
    queue.move_item(gone, Some(active));
    queue.move_item(active, Some(gone));
    queue.jump(gone);
    assert_eq!(queue.in_play_order().cloned().collect::<Vec<Slot>>(), remaining);
    assert_eq!(queue.current().cloned(), before_current);
    assert_eq!(queue.place(), before_place);

    // A name is not used again, even after everything left.
    let mut queue = Queue::new(rows(&[7]), 0, ShuffleMode::Off, RepeatMode::Off, 5);
    let mut known = BTreeMap::new();
    let mut ever = BTreeSet::new();
    note_new(&queue, &BTreeSet::new(), &mut known, &mut ever);
    let only = queue.current().expect("current").ordinal;
    queue.remove(&[only]);
    assert!(queue.current().is_none());
    assert!(queue.in_play_order().next().is_none());
    let before = active_ordinals(&queue);
    queue.append(rows(&[8]));
    note_new(&queue, &before, &mut known, &mut ever);
    assert_ne!(queue.current().expect("current").ordinal, only);
}

#[test]
fn moving_while_shuffled() {
    let original = vec![0i64, 1, 2, 3, 4, 5, 6, 7];
    let mut queue = Queue::new(rows(&original), 2, ShuffleMode::Tracks, RepeatMode::Off, 2024);
    let before = tracks(&queue);
    let moving_ordinal = queue.in_play_order().nth(5).expect("moving slot").ordinal;
    let anchor_ordinal = queue.in_play_order().nth(1).expect("anchor slot").ordinal;
    let moving_track = before[5];
    let current = queue.current().expect("current").ordinal;

    queue.move_item(moving_ordinal, Some(anchor_ordinal));
    let mut expected = before.clone();
    expected.remove(5);
    expected.insert(1, moving_track);
    assert_eq!(tracks(&queue), expected);
    assert_eq!(queue.current().expect("current").ordinal, current);

    queue.move_item(current, None);
    let current_track = queue.current().expect("current").entry.track.0;
    let position = expected
        .iter()
        .position(|&track| track == current_track)
        .expect("current track");
    expected.remove(position);
    expected.push(current_track);
    assert_eq!(tracks(&queue), expected);
    assert_eq!(queue.current().expect("current").ordinal, current);

    queue.set_shuffle(ShuffleMode::Off);
    assert_eq!(tracks(&queue), original);
    assert_eq!(queue.current().expect("current").ordinal, current);
}

+++
id = "ENG-01"
title = "Queue logic"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-queue/src/order/", "crates/au-queue/src/history/", "crates/au-queue/tests/order.rs"]
requirements = ["R-PLY-04"]
+++

# ENG-01 · Queue logic

**Goal:** A queue that always does what people expect with next, previous, shuffle and play next.

**Read:** [04-engine](../contracts/04-engine.md)

## Interfaces

```rust
pub struct Slot { pub ordinal: u32, pub entry: QueueEntry }     // the queue hands out the ordinals
pub struct Queue; impl Queue { pub fn new(items: Vec<QueueEntry>, start: usize, shuffle: ShuffleMode, repeat: RepeatMode, seed: u64) -> Self; pub fn current(&self) -> Option<&Slot>; pub fn place(&self) -> Option<u32>; pub fn peek_next(&self) -> Option<&Slot>;
    pub fn advance(&mut self, why: Advance) -> Option<&Slot>; pub fn previous(&mut self) -> Option<&Slot>; pub fn play_next(&mut self, e: Vec<QueueEntry>); pub fn append(&mut self, e: Vec<QueueEntry>); pub fn remove(&mut self, ordinals: &[u32]);
    pub fn move_item(&mut self, ordinal: u32, before: Option<u32>); pub fn jump(&mut self, ordinal: u32); pub fn set_shuffle(&mut self, m: ShuffleMode); pub fn set_repeat(&mut self, m: RepeatMode); pub fn in_play_order(&self) -> impl ExactSizeIterator<Item = &Slot>; }
pub enum Advance { Ended, Skipped }
```

## Tests first

- `peek_equals_advance`: for 10 000 random operation sequences, `peek_next` always equals what `advance` returns. Preloading depends on this.
- `shuffle_keeps_current_and_plays_all_once`.
- `unshuffle_returns_to_original_order` at the current song.
- `play_next_order`: two calls play in the order they were added, ahead of the rest, also while shuffled.
- `repeat_one_only_on_end`: a song that ended repeats; pressing next moves on.
- `previous_uses_history`: after a jump, previous goes back to what was heard before.
- `removing_current_moves_on`.
- `ordinals_are_names`: through any mix of adding, moving, shuffling and removing, an ordinal always means the same entry and is never handed out twice; removing or moving one that is gone does nothing.
- `moving_while_shuffled` changes only the shuffled order.

## Build

- Two orders over the same slots: the one without shuffle and the one that is played.
- Fisher–Yates with the given seed. `Albums` and `Smart` behave like `Tracks` until ENG-03.
- "Press previous within 3 s goes back, later restarts the song" belongs to ENG-05.

## Verify

```sh
cargo test -p au-queue --locked --test order
```

## Done when

- The property test runs 10 000 cases in under 10 s.

+++
id = "ENG-03"
title = "Smart shuffle"
milestone = "M5"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-02"]
resources = ["crates/au-queue/src/shuffle/", "crates/au-queue/tests/shuffle.rs"]
requirements = ["R-QUE-02"]
+++

# ENG-03 · Smart shuffle

**Goal:** Shuffle that feels random to a person.

**Read:** [04-engine](../contracts/04-engine.md)

## Interfaces

`order(items: &[QueueEntry], mode, rules: &ShuffleRules, now: UnixMs, seed) -> Vec<usize>`; `ShuffleRules` is in the contract (setting `shuffle.rules`).

## Tests first

- `artist_gap`: no artist twice within 3 songs when that is possible; when it is not, spread as evenly as possible.
- `albums_mode_keeps_discs_and_order`.
- `recent_songs_come_later`: songs played this week land in the first quarter three times less often, over 1 000 seeds.
- `skip_rules_never_empty_the_queue`.
- `every_song_once`.
- `reshuffle_differs`, and the first song is not the last one heard.

## Build

- Weighted order first, then fix gaps with local swaps. Under 20 ms for 10 000 songs.

## Verify

```sh
cargo test -p au-queue --locked --test shuffle
```

## Done when

- `peek_equals_advance` from ENG-01 still holds.

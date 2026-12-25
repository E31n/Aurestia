+++
id = "ENG-02"
title = "Several queues"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-06"]
resources = [
  "crates/au-queue/src/contexts/",
  "crates/au-queue/tests/contexts.rs",
  "crates/au-engine/src/handlers/queues/",
  "crates/au-engine/tests/queues.rs",
]
requirements = ["R-QUE-01"]
+++

# ENG-02 · Several queues

**Goal:** Leave an album half way, play something for the gym, come back to the same second.

**Read:** [04-engine](../contracts/04-engine.md), [05-store](../contracts/05-store.md)

## Interfaces

`Contexts::{active, switch, create, rename, delete, list}` and the handlers for `Switch`, `Create`, `Rename`, `Delete`.

## Tests first

- `each_queue_keeps_everything`: song, position within 1 s, shuffle order, repeat, speed.
- `switching_while_playing` fades out, switches, continues in the new queue.
- `play_something_new_uses_the_active_queue`, and offers "in a new queue" in the menu.
- `delete_active_switches_first`.
- `twenty_queues_of_5000` switch in under 50 ms.

## Build

- Switch with `playback::saved` and `playback::bring_back(.., true)`. `Query::Queue` for a queue that does not play answers `NotFound` in `handlers/queue/mod.rs` until this card routes it here.
- ENG-05 routes these four intents here; nothing else in the playback handler changes.

## Verify

```sh
cargo test -p au-queue --locked --test contexts
cargo test -p au-engine --locked --test queues
```

## Done when

- `UIX-21` works with it unchanged.

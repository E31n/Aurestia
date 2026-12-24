+++
id = "LIB-05"
title = "Queue and playlist repositories"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["LIB-01"]
resources = [
  "crates/au-store/src/queues/",
  "crates/au-store/src/playlists/",
  "crates/au-store/tests/queues.rs",
  "crates/au-store/tests/playlists.rs",
  "crates/au-store/migrations/0003_queue_current.sql",
]
requirements = ["R-PLY-03", "R-QUE-01"]
+++

# LIB-05 · Queue and playlist repositories

**Goal:** Queues and playlists survive restarts and stay cheap to edit.

**Read:** [05-store](../contracts/05-store.md), [04-engine](../contracts/04-engine.md)

## Interfaces

`QueueRepo` and `PlaylistRepo` from the contract.

## Tests first

- `position_save_is_small`: saving the position 1 000 times never rewrites `queue_items`.
- `exactly_one_active_queue`, also after deleting the active one (the newest remaining becomes active; the last one cannot be deleted).
- `move_rewrites_one_row`: moving item 9 999 to the front of a 10 000-item playlist changes one row.
- `same_track_twice_is_fine`: removing one of two equal entries keeps the other.
- `rank_never_runs_out`: 5 000 inserts at the same spot stay ordered, with ranks under 64 characters (rebalance when needed).

## Build

- Rank strings use a base-62 midpoint between neighbours.
- Deleting a track removes it from queues and fixes `current_ordinal`.

## Verify

```sh
cargo test -p au-store --locked --test queues --test playlists
```

## Done when

- Both files pass, and a 10 000-item queue loads in under 30 ms.

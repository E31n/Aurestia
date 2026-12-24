+++
id = "ENG-06"
title = "Session that survives restarts"
milestone = "M1"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-05", "LIB-05", "LIB-04"]
resources = ["crates/au-engine/src/session/", "crates/au-engine/tests/session.rs"]
requirements = ["R-PLY-03"]
+++

# ENG-06 · Session that survives restarts

**Goal:** Close the app, open it, and be exactly where you were.

**Read:** [04-engine](../contracts/04-engine.md), [05-store](../contracts/05-store.md)

## Tests first

- `restores_queue_position_and_modes`: queue, song, position within 2 s, shuffle order, repeat, and all `DspSettings` (volume, EQ, crossfade, gain mode). Playback stays paused.
- `crash_loses_at_most_five_seconds`.
- `missing_track_is_skipped`: if the current song is gone, the next one becomes current.
- `first_start_is_empty_not_an_error`.

## Build

- Save the position every 5 s while playing, and at once on pause, seek, track change and shutdown. Save the order only when it changed.
- Restore before the first slice is published, so the UI never flashes an empty state.

## Verify

```sh
cargo test -p au-engine --locked --test session
```

## Done when

- Restoring a 10 000-song queue takes under 100 ms.

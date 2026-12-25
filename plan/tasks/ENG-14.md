+++
id = "ENG-14"
title = "Loops, timers, trims"
milestone = "M5"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-05", "LIB-04"]
resources = ["crates/au-engine/src/handlers/practice/", "crates/au-engine/tests/practice.rs"]
requirements = ["R-PRA-01", "R-PLY-07", "R-PLY-05"]
+++

# ENG-14 · Loops, timers, trims

**Goal:** Small tools that turn a player into an instrument teacher and a good-night companion.

**Read:** [04-engine](../contracts/04-engine.md), [03-audio](../contracts/03-audio.md)

## Interfaces

Handlers for `SetLoop`, `Sleep`, `StopAfterCurrent` and `SetTrim`.

## Tests first

- `loop_from_two_lyric_lines` starts 150 ms before the first word.
- `loop_ends_with_the_song`, unless kept.
- `sleep_fades_out` over 20 s, pauses, and restores the volume; pressing play in time cancels it.
- `end_of_track_and_queue`.
- `practice_speed_is_per_queue`.
- `trim_applies_to_the_next_start`, and is refused when it leaves less than 5 s.

## Build

- Write `loop_range`, `sleep` and `stop_after_current` into the playback slice, and call `playback::look_again` after a change of the last two or of a trim.
- Timers use the monotonic clock and survive the computer sleeping: past due means now.

## Verify

```sh
cargo test -p au-engine --locked --test practice
```

## Done when

- Works with fakes.

+++
id = "DSP-04"
title = "Speed and pitch"
milestone = "M5"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["AUD-03", "SPK-04"]
resources = ["crates/au-dsp/src/stretch/", "crates/au-dsp/tests/stretch.rs", "crates/au-audio/tests/stretch.rs"]
requirements = ["R-DSP-05", "R-PRA-01"]
+++

# DSP-04 · Speed and pitch

**Goal:** Slow a solo down without lowering it; move a song to your key without changing its speed.

**Read:** [03-audio](../contracts/03-audio.md), [spike reports](../spikes/README.md)

## Interfaces

`Stretcher` (replaces the stub, implements `LengthNode`) with the library SPK-04 chose.

## Tests first

- `pitch_is_kept` within 3 cents from 0.5× to 2×.
- `semitones_are_exact` within 3 cents from -12 to +12.
- `one_and_zero_are_bit_identical`.
- `position_follows_the_song`: after 60 s at 0.75×, the position is 45 s ± 20 ms, and lyrics stay in sync.
- `gapless_still_holds` at 1.25×. `the_last_note_is_heard`: `finish` gives out what is left.
- `changing_speed_does_not_click`.

## Build

- Runs before the EQ. Report the delay so positions stay right.

## Verify

```sh
cargo test -p au-dsp --locked --test stretch
cargo test -p au-audio --locked --test stretch
```

## Done when

- Real-time factor under 0.05 in release; also works on WASM.

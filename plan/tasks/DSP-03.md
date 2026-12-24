+++
id = "DSP-03"
title = "Crossfade"
milestone = "M5"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["AUD-04"]
resources = [
  "crates/au-dsp/src/xfade/",
  "crates/au-dsp/tests/xfade.rs",
  "crates/au-audio/src/pipeline/",
  "crates/au-audio/tests/xfade.rs",
]
requirements = ["R-DSP-04"]
+++

# DSP-03 · Crossfade

**Goal:** Songs melt into each other, except where they already belong together.

**Read:** [03-audio](../contracts/03-audio.md)

## Interfaces

`XfadeMixer` (replaces the stub) with equal-power and linear curves.

## Tests first

- `level_stays_even`: two noises keep their loudness within 1 dB through the fade.
- `same_album_in_order_stays_gapless`.
- `short_songs`: the fade is at most a third of the shorter song.
- `skip_during_a_fade`, `seek_during_a_fade`, `pause_during_a_fade`.
- `slow_network`: if the next song is not ready, the fade gets shorter, never silent.
- `advanced_comes_at_the_middle`.

## Build

- Hold as much of the next song as the fade needs.

## Verify

```sh
cargo test -p au-dsp --locked --test xfade
cargo test -p au-audio --locked --test xfade --test pipeline
```

## Done when

- All of AUD-03's tests still pass unchanged.

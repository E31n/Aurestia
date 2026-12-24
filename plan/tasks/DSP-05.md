+++
id = "DSP-05"
title = "Skipping silence and trimming"
milestone = "M5"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["AUD-03"]
resources = ["crates/au-dsp/src/silence/", "crates/au-dsp/tests/silence.rs", "crates/au-audio/tests/silence.rs"]
requirements = ["R-PLY-06", "R-PLY-05"]
+++

# DSP-05 · Skipping silence and trimming

**Goal:** No more waiting through hidden-track silence or crowd intros.

**Read:** [03-audio](../contracts/03-audio.md)

## Interfaces

`SilenceGate` (replaces the stub, implements `LengthNode`: it takes 10 s and gives half a second) and `find_silence(samples, rate) -> (head_ms, tail_ms)`.

## Tests first

- `long_silence_shrinks`: 10 s becomes 0.5 s; a 400 ms pause stays.
- `quiet_music_is_not_silence`: a fade at -50 dBFS stays.
- `position_and_lyrics_stay_right` after a jump.
- `one_call_passes_or_skips`, never both. `short_pause_at_the_end_is_kept`: `finish` gives it back.
- `trim_markers_win`: playback starts and ends exactly there, and still joins gaplessly.
- `gapless_albums_are_left_alone`.

## Build

- Silence: under -60 dBFS for more than 1.5 s, with 20 ms fades.

## Verify

```sh
cargo test -p au-dsp --locked --test silence
cargo test -p au-audio --locked --test silence
```

## Done when

- Off by default, and free when off.

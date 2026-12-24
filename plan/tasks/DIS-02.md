+++
id = "DIS-02"
title = "Tempo, beats and key"
milestone = "M5"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-analysis/src/beat/", "crates/au-analysis/src/key/", "crates/au-analysis/tests/beat_key.rs"]
requirements = ["R-DIS-02", "R-MIX-01"]
+++

# DIS-02 · Tempo, beats and key

**Goal:** Know the BPM, where the beats are, and the key.

**Read:** [01-core](../contracts/01-core.md), [dependencies](../dependencies.md)

## Interfaces

`beats(pcm, rate) -> BeatGrid { bpm, confidence, beats_ms: Vec<u32>, downbeat: u8 }`, `key(pcm, rate) -> (MusicalKey, f32)`, `harmonic_distance(a, b) -> u8`.

## Tests first

- `click_tracks` from 60 to 200 BPM within 0.5 BPM, beats within 15 ms.
- `half_and_double_time`: a 170 BPM drum pattern is not 85.
- `synthetic_chords` in all 24 keys.
- `no_beat_low_confidence`: ambient noise.
- `camelot_neighbours`: 8A to 8A 0, 9A 1, 8B 1, 3A far.

## Build

- Onset strength, autocorrelation, dynamic programming for the grid. Chroma with key profiles. Everything on `realfft`.

## Verify

```sh
cargo test -p au-analysis --locked --test beat_key
```

## Done when

- On 30 labelled public-domain pieces: tempo right on at least 25, key on at least 20. The list is in the test folder.

+++
id = "DSP-06"
title = "Ambient sounds"
milestone = "M5"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["AUD-03"]
resources = ["crates/au-dsp/src/ambient/", "crates/au-dsp/tests/ambient.rs", "crates/au-audio/tests/ambient.rs", "assets/ambient/"]
requirements = ["R-AMB-01"]
+++

# DSP-06 · Ambient sounds

**Goal:** Rain under your music, or rain alone.

**Read:** [03-audio](../contracts/03-audio.md), [lobby](../design/lobby.md)

## Interfaces

`AmbientMixer` (replaces the stub); sounds: rain, brown noise, vinyl crackle, café, fire, wind, train, waves.

## Tests first

- `loops_are_seamless`: no step at the loop point.
- `works_without_music`: ambient plays while the queue is paused, if wanted.
- `own_volume`: replay gain, EQ and crossfade do not touch it; the main volume does.
- `three_layers_at_once`.

## Build

- Noise, crackle and rain are generated; the others are recordings under CC0 with `SOURCES.md`. All together under 5 MB as Opus.

## Verify

```sh
cargo test -p au-dsp --locked --test ambient
cargo test -p au-audio --locked --test ambient
```

## Done when

- Every sound has a proven licence.

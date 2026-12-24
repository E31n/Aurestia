+++
id = "DIS-01"
title = "Audio analysis in the background"
milestone = "M5"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["AUD-01", "LIB-06"]
resources = [
  "crates/au-analysis/src/features/",
  "crates/au-analysis/src/loudness/",
  "crates/au-analysis/src/jobs/",
  "crates/au-analysis/tests/analysis.rs",
]
requirements = ["R-DIS-01", "R-DSP-03"]
+++

# DIS-01 · Audio analysis in the background

**Goal:** Learn how every song sounds without anyone noticing.

**Read:** [architecture](../architecture.md), [05-store](../contracts/05-store.md), [dependencies](../dependencies.md)

## Interfaces

`Analyzer::run(db, open, rt, budget)`, `features(pcm) -> Features`, `distance(a, b) -> f32`, `loudness(pcm) -> Loudness`.

## Tests first

- `same_song_other_codec_is_near`: FLAC and 128 kbps MP3 are nearer to each other than to any other fixture.
- `loudness_matches_reference` within 0.2 LU; used only when a file has no replay gain.
- `pauses_for_playback_and_battery`, and continues later.
- `resumes_where_it_stopped`; a new algorithm version redoes the work.
- `server_tracks_only_if_cached`: never download just to analyse.

## Build

- `bliss-audio` with feature `analysis`; decode with our own decoder to 22 050 Hz mono.
- One thread at low priority, 2 on mains power and an idle machine.
- Results are saved through `MediaRepo`. A version without a gain tag gets its gain from the loudness when it is read.

## Verify

```sh
cargo test -p au-analysis --locked --test analysis
```

## Done when

- 1 000 songs in under 15 minutes on the owner's PC with one thread.

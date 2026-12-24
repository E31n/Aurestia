+++
id = "DIS-04"
title = "Vibe Radio and harmonic order"
milestone = "M5"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["DIS-01", "DIS-02", "DIS-07"]
resources = ["crates/au-library/src/vibe/", "crates/au-library/tests/vibe.rs"]
requirements = ["R-DIS-01", "R-DIS-02"]
+++

# DIS-04 · Vibe Radio and harmonic order

**Goal:** Radio by how songs sound, not by what a tag says.

**Read:** [04-engine](../contracts/04-engine.md), [05-store](../contracts/05-store.md)

## Interfaces

`vibe::{neighbours(seed, avoid, limit) -> Vec<(TrackId, f32)>, harmonic_order(tracks) -> Vec<TrackId>}`.

## Tests first

- `stays_near_and_varies`: neighbours by sound; at most 2 songs per artist in 20, no repeat within 100.
- `drifts_with_the_listener`: the centre moves slowly towards songs that were played to the end.
- `joins_server_similarity` by rank when the server has it.
- `half_analysed_library`: unanalysed songs are filled in by `mixes::song_radio`, not left out.
- `harmonic_order_lowers_jumps`: total BPM and key distance at least halves compared with random order.

## Build

- A flat list of vectors in memory is fast enough for 100 000 songs. No vector database.

## Verify

```sh
cargo test -p au-library --locked --test vibe
```

## Done when

- 200 songs of radio from 50 000 tracks in under 100 ms.

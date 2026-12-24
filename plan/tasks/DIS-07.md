+++
id = "DIS-07"
title = "Everyday mixes and autoplay"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-07", "LIB-02", "LIB-04"]
resources = [
  "crates/au-library/src/mixes/",
  "crates/au-library/tests/mixes.rs",
  "crates/au-engine/src/handlers/discovery/",
  "crates/au-engine/tests/discovery.rs",
]
requirements = ["R-SMT-02"]
+++

# DIS-07 · Everyday mixes and autoplay

**Goal:** Always something good to play next, before any audio analysis exists.

**Read:** [04-engine](../contracts/04-engine.md), [02-provider](../contracts/02-provider.md), [05-store](../contracts/05-store.md)

## Interfaces

`mixes::{list(ctx) -> Vec<MixCard>, build(MixKind, ctx) -> Vec<TrackId>, extend(session, played) -> Vec<TrackId>}` and the first half of `handlers::discovery` (everything but `SaveSmart`).

## Tests first

- `song_radio`: similar songs from the track's server when it can, mixed with same artist, genre and "played together"; at most 2 songs per artist in 20, no repeat within 100.
- `forgotten_favourites`: liked or often played, not heard for 90 days.
- `on_this_day` over earlier years, `recently_added`, `most_played`.
- `mixes_stay_the_same_for_a_day`, and say why they are there.
- `radio_refills` when 5 songs are left.
- `autoplay_continues` with similar songs when the setting is on, marked `Autoplay`; off means stop.
- `vibe_radio_is_song_radio` until DIS-04.
- `small_library`: 30 songs give short mixes, not errors.

## Build

- Skipping within 20 s moves a radio away from that song.
- Random choices use a seed made from the date.

## Verify

```sh
cargo test -p au-library --locked --test mixes
cargo test -p au-engine --locked --test discovery
```

## Done when

- Any mix from 50 000 songs in under 100 ms.

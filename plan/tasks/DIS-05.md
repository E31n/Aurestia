+++
id = "DIS-05"
title = "Smart playlists and Vibe Radio in the engine"
milestone = "M5"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["DIS-03", "DIS-04", "ENG-11"]
resources = ["crates/au-engine/src/handlers/discovery/", "crates/au-engine/tests/discovery.rs", "crates/au-engine/tests/vibe.rs"]
requirements = ["R-SMT-01", "R-DIS-01", "R-DIS-02"]
+++

# DIS-05 · Smart playlists and Vibe Radio in the engine

**Goal:** Smart playlists and Vibe Radio behave like any other playlist.

**Read:** [04-engine](../contracts/04-engine.md)

## Interfaces

`SaveSmart`, `TrackFilter::Rules`, `MixKind::VibeRadio` by sound, "Order by key and tempo" as a queue action, and the background analysis with `LibrarySlice.analysed`.

## Tests first

- `save_smart_and_edit`.
- `smart_playlist_updates_after_a_like`, at most once a second.
- `vibe_radio_uses_sound_when_analysed`.
- `analysis_starts_when_idle`, stops for playback trouble, battery, or when `library.analysis` is off.
- All tests of DIS-07 still pass.

## Build

- The web and builds without the feature `analysis` keep the everyday radio.

## Verify

```sh
cargo test -p au-engine --locked --test discovery --test vibe
```

## Done when

- Works with fakes.

+++
id = "AND-14"
title = "Android sound and practice"
milestone = "M5"
size = "L"
role = "primary"
review = "deep"
gate = "none"
depends = ["AND-13", "DSP-02", "DSP-03", "DSP-04", "DSP-05", "DSP-06", "ENG-14", "ENG-15"]
resources = ["android/feature-sound/", "android/playback/", "android/home-tiles/", "crates/au-ffi/src/dsp/"]
requirements = ["R-DSP-01", "R-DSP-04", "R-DSP-05", "R-DSP-06", "R-PLY-06", "R-AMB-01", "R-PRA-01"]
+++

# AND-14 · Android sound and practice

**Goal:** The same sound tools as on the desktop.

**Read:** [03-audio](../contracts/03-audio.md), [spike reports](../spikes/README.md), [04-engine](../contracts/04-engine.md), [app](../design/app.md)

## Tests first

- `dsp_equals_desktop`: the same input and settings give the same output as `au-dsp` within 1e-4.
- `bluetooth_profile_switches_by_itself`.
- `no_offload_when_effects_are_on`, and offload returns when they are off.
- `crossfade_between_two_streams` without a gap in the session.
- Screens: EQ, crossfade, speed, ambient, loop from lyrics, sleep timer; lobby tile `ambient`.

## Build

- With ExoPlayer: an `AudioProcessor` calling `au-dsp` through `au-ffi::dsp` with direct buffers; crossfade and ambient need a second player. With the Rust engine: only the screens and the tile.

## Verify

```sh
cd android && ./gradlew :playback:testDebugUnitTest :feature-sound:testDebugUnitTest :home-tiles:testDebugUnitTest
```

## Done when

- Battery cost of the EQ is measured and written down.

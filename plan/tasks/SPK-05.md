+++
id = "SPK-05"
title = "Spike: Rust core on Android, and which engine plays the audio"
milestone = "M0"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-06", "SPK-04"]
resources = ["spikes/SPK-05/", "plan/spikes/SPK-05.md"]
requirements = ["R-OS-03"]
+++

# SPK-05 · Spike: Rust core on Android, and which engine plays the audio

**Goal:** Prove the UniFFI round trip on a phone and decide between ExoPlayer and our own engine with battery numbers.

**Read:** [03-audio](../contracts/03-audio.md), [decisions](../decisions.md), [spike reports](../spikes/README.md)

## Tests first

On a real phone with the screen off:
- Kotlin implements a Rust trait, Rust calls it, events come back: 1 000 round trips under 1 s, no leak after 10 000.
- `next_request` as a Kotlin flow: a request sent before any screen exists, and one sent while the screen is being rebuilt after a turn, each arrive exactly once.
- ExoPlayer in a `MediaSessionService` plays two tracks gaplessly; lock screen controls work.
- The SPK-04 engine behind Media3's `SimpleBasePlayer` does the same.
- Battery drain and glitches over 60 minutes for both.

## Build

- The contract reaches Kotlin as JSON text through a handful of functions, with `kotlinx.serialization` classes generated from `crates/au-contracts` (ADR-31). Build the smallest generator that works, and measure a page of 500 tracks, one playback slice and a widget frame of 300 blocks. If that is too slow, say what would be faster. From the UniFFI 0.33 manual, for the typed calls into Kotlin: no tuples, fixed arrays, `BTreeMap` or `Arc` around a record, and a record cannot contain itself.
- UniFFI 0.33 with a foreign trait for the audio adapter, events pushed from Kotlin; `cargo-ndk` with NDK 28 (16 KB pages).
- Audio focus, becoming-noisy, and a phone call for both variants.
- If no phone is connected, use the emulator for function and leave the battery rows empty for the owner. Say so in the report.

## Verify

```sh
cd spikes/SPK-05 && ./gradlew installDebug
```

## Done when

- The report confirms ADR-12 or proposes its replacement, with the numbers.

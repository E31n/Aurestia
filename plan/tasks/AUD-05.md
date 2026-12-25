+++
id = "AUD-05"
title = "Sound in the browser"
milestone = "M2"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["AUD-03", "SPK-02"]
resources = ["crates/au-audio/src/output_web/", "crates/au-audio/tests/web_output.rs"]
requirements = ["R-PLY-01"]
+++

# AUD-05 · Sound in the browser

**Goal:** The same engine plays in a browser tab without crackling.

**Read:** [03-audio](../contracts/03-audio.md), [architecture](../architecture.md)

## Interfaces

`WebSink` implementing `Sink`: it runs in the engine's worker and sends finished samples to an audio worklet, which reports how much it has played (`Ask::ahead`) and drops what waits on `Place::Now`. `WebOutput` on the page: creates the audio context and the worklet, hands the worker its port, sets volume and device, and is the `PcmTap` of the page.

## Tests first

In headless Chrome:
- `gapless_in_browser`: AUD-03's sine test through an offline audio context.
- `busy_page_does_not_stutter`: 100 ms main-thread blocks cause no underrun.
- `volume_and_pause_are_immediate`, although samples wait in the worklet; after a seek nothing old is heard.
- `waits_for_a_click`: before the user interacts, loading works and `play` starts on the first gesture.
- `background_tab_keeps_playing` for 5 minutes.

## Build

- Use the thread model and flags of [SPK-02](../spikes/SPK-02.md) and ADR-60: `RustAudio` runs in a worker of its own, the engine worker holds an `AudioBackend` that sends each call as a message and gets the events back in order. 400 ms wait in front of the worklet.
- Measure pause and seek while a library is imported: under 100 ms in Chrome and Firefox. The spike reached 50 and 112 ms for 19 of 20.
- Output devices through `setSinkId` where it exists; otherwise only the default.

## Verify

```sh
wasm-pack test --headless --chrome crates/au-audio -- --test web_output
```

## Done when

- `sound` works, also before the first song, once the user has touched the page.

- 10 minutes of music in Chrome and Firefox without an underrun.

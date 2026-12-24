+++
id = "SPK-02"
title = "Spike: GPUI, audio and SQLite in the browser"
milestone = "M0"
size = "L"
role = "developer"
review = "deep"
gate = "owner"
depends = ["FND-01"]
resources = ["spikes/SPK-02/", "plan/spikes/SPK-02.md"]
requirements = ["R-Q-01"]
+++

# SPK-02 · Spike: GPUI, audio and SQLite in the browser

**Goal:** Decide whether one GPUI codebase really serves the web, before the web tasks start.

**Read:** [architecture](../architecture.md), [decisions](../decisions.md), [quality](../quality.md), [spike reports](../spikes/README.md)

## Tests first

Measured in Chrome and Firefox on the owner's PC, and in Chrome on an Android phone:
- Compressed download of a `gpui-kit` page with a list, a text field and an image: target 12 MB.
- First usable screen on a throttled 20 Mbit/s connection: target 6 s.
- Typing works, including an input method (Japanese or Hindi) and paste.
- 60 s of a generated sine plays without a gap while the UI scrolls a 10 000-row list.
- 50 000 rows in SQLite on OPFS: prefix search p95 under 10 ms; data is there after a reload.
- All of it in the one worker at the same time: while 10 000 songs are being imported and the search index is rebuilt, the sound has no gap, and a tap on pause or a seek acts within 100 ms.

## Build

- Build and measure the model of ADR-27 first, on stable Rust and served without special headers:
  - The page draws: GPUI with `single_threaded_web()`.
  - One worker holds engine, network, decoding and SQLite (`sahpool`, which needs a worker).
  - A small audio worklet in plain JavaScript plays finished samples. The worker sends them through a `MessagePort` of its own, so a busy page cannot make the sound stutter.
  - Page and worker exchange MessagePack. Measure one playback slice, a widget frame of 300 blocks and a page of 500 tracks.
  - One thing only the page can do, with an answer: it asks for `storage.persist()`, and the engine shows the result.
  - If imports disturb the sound: shorter transactions first, then SQLite in a worker of its own.
- Only if that misses a target: shared memory (nightly, `-Zbuild-std`, atomics, `Cross-Origin-Opener-Policy: same-origin` with `Cross-Origin-Embedder-Policy`). Note the exact flags, what it gains, and what it does to pictures from other hosts.
- For comparison: cpal's Web Audio backend, which works on the page's own thread.
- Already known (2026-12-24, desktop Chromium): `gpui-kit` without its default features builds on stable Rust in one thread, 3.4 MB as Brotli, runs without special headers, draws the same with WebGPU and WebGL2, and scrolls 10 000 rows at 60 frames per second. `strip = true` removes a section that `wasm-bindgen` wants; use `"debuginfo"`. The kit loads its icons over the network there, so bundle ours.
- Art links: does the wiki answer its API with `&origin=*`, and may its pictures be read from another page?
- Check: WebGL2 fallback when WebGPU is missing, screen reader output, CJK text without system fonts, touch scrolling, the software keyboard on a phone, Safari if a Mac is available.

## Verify

```sh
cd spikes/SPK-02 && trunk build --release && python serve.py
```

## Done when

- The report ends with one recommendation for the owner: go, go with limits (list them), or no-go with the fallback from `risks.md`.
- It names the toolchain, flags, audio backend and thread model that LIB-07, AUD-05, PLT-06 and APP-02 will use.

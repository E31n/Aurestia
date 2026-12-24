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

## Build

- Compare cpal's Web Audio backend on stable Rust with `audioworklet` on nightly with threads. Note the exact flags.
- Compare two thread models and measure what one slice update costs: (a) shared memory, engine on the main thread, database closures on a worker; (b) the whole engine in a worker, JSON messages to the page. SQLite uses the `sahpool` VFS in both.
- Serve with `Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy: require-corp`. Check that a cross-origin `fetch` with CORS headers still works.
- Check: WebGL2 fallback when WebGPU is missing, screen reader output, CJK text without system fonts, touch scrolling, the software keyboard on a phone, Safari if a Mac is available.

## Verify

```sh
cd spikes/SPK-02 && trunk build --release && python serve.py
```

## Done when

- The report ends with one recommendation for the owner: go, go with limits (list them), or no-go with the fallback from `risks.md`.
- It names the toolchain, flags, audio backend and thread model that LIB-07, AUD-05, PLT-06 and APP-02 will use.

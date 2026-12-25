# SPK-02 · Music, a library and GPUI in the browser

**Question** Can GPUI draw the player while a single worker decodes audio and writes a large library to SQLite on OPFS?

**Answer** Use GPUI with a separate audio worker. Sharing one worker lost nearly six seconds of audio in the Firefox comparison.

## Measured on desktop

Windows, Intel Xe, headless Chrome 149 and Firefox 153, 1280 × 800. The page used WebGPU in Chrome and WebGL in Firefox. Both ran without cross-origin isolation. The page displays a generated test image and scrolls a 10,000-row list. A worklet checks a known test signal while the worker decodes the same duration of FLAC from the test kit. These are buffer measurements, not a listening test.

| Check | Target | Chrome | Firefox |
|---|---|---|---|
| First frame and ready, 20 Mbit/s | Ready by 6 s | 1.99 s and 2.71 s | 1.56 s and 2.29 s |
| Import 50,000 records in groups of 500 | Survive reload | 1.77 s, all present | 12.97 s, all present |
| Prefix search p95, 400 requests, FTS5 rank | Under 10 ms | 30.6 ms | 230 ms |
| Prefix search p95, first 500 candidates ranked in Rust | Under 10 ms | 2.4 ms | 14 ms |
| Scroll while playing, first phase | No gaps | 60 fps, no gaps in 30 s | 60 fps, no gaps in 20 s |
| Import and rebuild, one worker | No gaps | No gaps | 20 gaps totalling 9.33 s |
| Pause, resume and seek, one worker | Each under 100 ms | p95 50 ms, worst 277 ms | p95 122 ms, worst 122 ms |

The final build was 4.48 MB with Brotli against a 12 MB budget. The page Wasm accounted for 3.86 MB and the worker Wasm for 0.60 MB. Both workers use the same module. The load timings above are from the original build. The measurements use a test schema and generated rows. The bounded search trades ranking completeness for latency. Firefox still misses the search target.

### The Firefox comparison

The same script ran twice with 20 s of scrolling followed by 20 s of imports, indexing and controls. In the first phase both versions played continuously.

| During writes | Shared worker | Dedicated audio worker |
|---|---|---|
| Gaps | 15 | 0 |
| Missing audio | 5,993 ms | 0 ms |
| Controls acknowledged | 37 | 93 |
| Median, p95, worst acknowledgement | 7, 24, 141 ms | 26, 112, 191 ms |

The separate worker kept at least 389 ms of a 400 ms buffer. The two runs acknowledged different numbers of controls, so their latency percentiles are not directly comparable. Even small transactions held the Firefox worker for 157 ms. Separating decoding fixed the dropouts. The 100 ms control target remains open. The harness now counts completed jobs after the initial import so later rounds can start reliably. These figures predate that bookkeeping correction.

### Passing state between threads

Thirty MessagePack samples per type. Whole time is the median from the worker to the page, including decoding. Read time is p95 on the page.

| Payload | Bytes | Chrome whole / read | Firefox whole / read |
|---|---|---|---|
| Playback slice | 1,286 | 1 / 0.1 ms | 12 / 1 ms |
| 300-block frame | 23,165 | 1 / 0.9 ms | 7 / 2 ms |
| 500 songs | 457,759 | 2 / 1.5 ms | 10 / 7 ms |

### Input and storage

Typing and clipboard input worked. Chrome exercised Japanese composition. Firefox exercised text insertion only. Browser font fallback and an input textarea do not give the canvas an accessible tree. The wiki API answered cross-origin requests, but its images lacked the header that permits reading them. Use the art relay. Reload kept all rows even though Chrome denied persistence and Firefox gave no decision. Treat local data as evictable.

## Reproduction

Use stable Rust with the wasm32-unknown-unknown target, gpui-kit 1.1.0, Trunk 0.22.3, wasm-bindgen 0.2.130, wasm-opt 134 and Brotli. The spike has its own workspace and lockfile. Keep thin LTO, one codegen unit and strip = "debuginfo" so wasm-bindgen sees target features. The page optimises for size, the worker for speed.

From the repository root run the following in PowerShell with those tools on PATH. The optional build script also accepts a tools directory.

~~~powershell
& ./tools/enter.ps1
Set-Location spikes/SPK-02
trunk build --release
python serve.py --mbit 20
~~~

In a second shell set PLAYWRIGHT to the installed playwright-core directory and PROFILES to a fresh temporary directory. Run the commands below from the spike. Use an isolated test desktop for clipboard tests. The sound duration is divided equally between scrolling alone and combined load. Use 120 for a full minute of each.

~~~powershell
node measure.mjs chrome http://localhost:8092/ load
node measure.mjs chrome http://localhost:8092/?webgl load
node measure.mjs firefox http://localhost:8092/ store
node measure.mjs firefox http://localhost:8092/ message
node measure.mjs firefox http://localhost:8092/?one sound 120
node measure.mjs firefox http://localhost:8092/ sound 120
~~~

## Decision for the next cards

Amend ADR-27 if the owner agrees. LIB-07 should keep rusqlite 0.44, sqlite-wasm-rs 0.7.1 with wasm-bindgen and sqlite-wasm-vfs 0.3.1 with sahpool in the engine worker. AUD-05 should decode in its own worker and send transferable buffers over a MessagePort directly to the AudioWorklet. PLT-06 should leave storage permission, clipboard, fonts and AudioContext creation on the page. APP-02 should use the engine bridge, bundle icons, allow WebGL fallback and supply accessible controls. No shared memory or special isolation headers were needed to prevent dropouts.

Before qualifying the web app, repeat both phases for a full minute each, recheck control latency under load, compare the page-thread cpal backend, verify accessibility and test on Android Chrome with touch, the software keyboard and a real IME. Safari and a device without CJK fonts remain unmeasured.

**Recommendation to the owner** Proceed with the separate audio worker for desktop browsers. Keep mobile, accessibility, Firefox search speed and control latency open until those checks pass.

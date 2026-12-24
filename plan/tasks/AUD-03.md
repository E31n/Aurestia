+++
id = "AUD-03"
title = "Playback pipeline and backend"
milestone = "M1"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["AUD-01", "AUD-02", "DSP-01"]
resources = [
  "crates/au-audio/src/pipeline/",
  "crates/au-audio/src/backend/",
  "crates/au-audio/src/tap/",
  "crates/au-audio/tests/pipeline.rs",
]
requirements = ["R-PLY-01", "R-PLY-04"]
+++

# AUD-03 · Playback pipeline and backend

**Goal:** Gapless playback, instant seeking and preloading behind the `AudioBackend` trait.

**Read:** [03-audio](../contracts/03-audio.md), [architecture](../architecture.md), [quality](../quality.md)

## Interfaces

`RustAudio::new(rt, sink: Box<dyn Sink>, open: ByteOpener) -> Arc<dyn AudioBackend>`, where `ByteOpener` turns a `StreamSource` into a `ByteSource`. Files work now; `Http` returns `Unsupported` until AUD-04.

## Tests first

All with `NullSink`:
- `gapless_through_the_pipeline`: the two sine halves play back to back; recorded output equals the original sine within 1e-3 across the join, and `Advanced` arrives.
- `gapless_across_sample_rates`: 44.1 kHz then 48 kHz has no silence and no click.
- `seek_is_fast_and_exact`: output after a seek starts within 80 ms and matches the reference samples. Every `Position` names the newest seek it contains.
- `stale_tokens_never_appear`: 200 random load, seek and skip calls; no event carries an old token after the new `Loaded`.
- `preload_can_be_replaced`: changing the next track 1 s before the end plays the new one.
- `loop_range_repeats_exactly`.
- `heard_counts_every_frame_once`: 60 s in a loop of one second are 60 s heard; seeks, pauses and skipped silence add nothing; at half speed it is half; exact at `Advanced` and `Ended`.
- `tap_returns_what_is_heard`: the tap lags the output by less than 50 ms.
- `pause_fades`: 30 ms, no click.

## Build

- One decode thread fills a ring buffer of 2 s for the current track and holds 5 s of the next one.
- The chain runs after joining the tracks, so effects never see a gap.
- `Position` counts frames that reached the device, minus its latency.
- `SilenceGate` and `Stretcher` give more or fewer frames than they take (`Moved`); the pipeline works with that from the start, although the stubs return what they got. The tests use a stand-in that halves and one that doubles.
- Call the stubbed nodes (`Stretcher`, `XfadeMixer`, `SilenceGate`, `AmbientMixer`) and `ShortSounds` where they belong, so later tasks never edit this folder. The stub of `ShortSounds` is silence.
- When nothing follows, `finish` of both length nodes gets the last frames out.
- Errors in the preloaded track are reported at once with its own token, so the engine can still replace it.
- Events go to the `AudioEvents` given to `start`, from one thread, in order.

## Verify

```sh
cargo test -p au-audio --locked --test pipeline
```

## Done when

- A 10-minute run of 100 short files on the owner's PC has no underrun. The hour-long one belongs to the milestone.

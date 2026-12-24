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

- Two halves with one short lock between them. A **control task** of the runtime takes the commands from a queue, opens, seeks and decodes ahead (2 s of the current song, 5 s of the next one), and sends every event. The sink's **`render`** only takes what is decoded, runs it through the nodes and writes down which frames of which song it gave. So nothing in here needs a thread of its own, it runs the same on `FakeRuntime`, on a computer and in the browser's worker, and a slow disk never holds up the sound.
- `render` never decodes, opens or waits. Without decoded frames it leaves silence and the control task sends `Waiting`.
- The chain runs after joining the tracks, so effects never see a gap.
- What is heard now is what was given minus `ahead` at the last call, moved on by the clock. `Position`, `Advanced`, `Ended` and `heard_ms` go by that, never by what was given.
- After a seek, a skip, a new `load` or an output that changed its format, the next block says `Place::Now`. A pause goes back to the place that is heard now, gives the 30 ms after it with a fade as `Now`, then silence; `play` goes on from exactly there.
- Mono and stereo files, any device: a mono device gets the mean, more than two channels get the first two, the rest is silent. The stream runs at the rate of the file when nothing else plays (`Sink::prefer`), otherwise the pipeline resamples into it.
- `Lost` with the device that plays: pause and `OutputLost`. Every change: `OutputsChanged`. `play` starts the sink again on the wished device, or on the default one when that is not there.
- After 10 s of pause the sink is stopped, so that the PC can sleep and other programs get the device.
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

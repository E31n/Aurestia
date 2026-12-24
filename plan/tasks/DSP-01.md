+++
id = "DSP-01"
title = "Processing chain, gain and limiter"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = [
  "crates/au-dsp/src/chain/",
  "crates/au-dsp/src/gain/",
  "crates/au-dsp/src/limiter/",
  "crates/au-dsp/src/balance/",
  "crates/au-dsp/src/eq/",
  "crates/au-dsp/src/stretch/",
  "crates/au-dsp/src/xfade/",
  "crates/au-dsp/src/ambient/",
  "crates/au-dsp/src/silence/",
  "crates/au-dsp/tests/chain.rs",
]
requirements = ["R-DSP-03"]
+++

# DSP-01 · Processing chain, gain and limiter

**Goal:** A safe place for every sound effect, with volume levelling that never clips.

**Read:** [03-audio](../contracts/03-audio.md)

## Interfaces

`Chain::new(dsp: &DspSettings, rate, channels)`, `Chain::update(&DspSettings)`, `Chain::set_track(gain: ReplayGain, same_album: bool)`, `Chain::process(Block)`. `EqNode`, `Stretcher`, `XfadeMixer`, `AmbientMixer`, `SilenceGate` exist as pass-through stubs in their own modules with their final signatures; later cards fill them. `SilenceGate` and `Stretcher` implement `LengthNode`, all others work in place.

## Tests first

- `flat_settings_change_nothing`: defaults with full volume are bit-identical.
- `changes_do_not_click`: stepping volume from 1 to 0 during a sine keeps sample-to-sample change under 0.02.
- `gain_uses_peak`: +9 dB gain with peak 0.9 is reduced so the output stays below -1 dBFS.
- `auto_mode`: neighbours from one album use album gain, otherwise track gain; no tags means 0 dB.
- `limiter_holds_ceiling`: full-scale noise with +12 dB never exceeds -1 dBFS.
- `mono_and_balance`.
- `no_allocation_in_process`: a counting allocator sees zero allocations over 1 000 blocks.

## Build

- Ramp every parameter over 20 ms.
- The limiter looks ahead 2 ms.
- `unsafe` is not needed here. Keep the crate free of I/O and threads.

## Verify

```sh
cargo test -p au-dsp --locked --test chain
cargo check -p au-dsp --locked --target wasm32-unknown-unknown
```

## Done when

- One second of stereo 48 kHz audio processes in under 2 ms in release with everything on.

+++
id = "DSP-02"
title = "Parametric EQ and headphone presets"
milestone = "M5"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["DSP-01"]
resources = ["crates/au-dsp/src/eq/", "crates/au-dsp/tests/eq.rs", "assets/eq/"]
requirements = ["R-DSP-01", "R-DSP-02"]
+++

# DSP-02 · Parametric EQ and headphone presets

**Goal:** Ten precise bands, and one search away from a corrected headphone.

**Read:** [03-audio](../contracts/03-audio.md), [dependencies](../dependencies.md)

## Interfaces

`EqNode` (replaces the stub), `response(&EqCurve, freqs: &[f32], rate: u32) -> Vec<f32>` for drawing, `parse_autoeq(&str) -> Result<EqCurve, CoreError>`, `HeadphoneIndex::{open, search(text) -> Vec<Headphone>, curve(id)}`, `builtin_presets()`.

## Tests first

- `measured_equals_drawn`: a sweep through the filter matches `response` within 0.1 dB from 20 Hz to 18 kHz.
- `flat_is_bit_identical`.
- `dragging_a_band_never_clicks` or becomes unstable, also at 20 kHz with Q 10.
- `autoeq_file`: preamp and all filter types from a real-format sample.
- `more_than_ten_filters` keeps the ten that matter most and says so.

## Build

- `biquad` coefficients, 64-bit state, 20 ms ramps between curves.
- Headphone data: AutoEq results turned into one compressed file by `assets/eq/build.py` from a pinned commit. Check the licence of the *results*, not only of the code `[verify]`. If unclear, ship no data and offer importing a file.

## Verify

```sh
cargo test -p au-dsp --locked --test eq
```

## Done when

- Ten bands cost under 1 ms per second of stereo audio.

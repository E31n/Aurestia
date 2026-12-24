+++
id = "DSP-07"
title = "Spectrum and beat"
milestone = "M3"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-dsp/src/spectrum/", "crates/au-dsp/tests/spectrum.rs"]
requirements = ["R-VIS-01", "R-HOM-07"]
+++

# DSP-07 · Spectrum and beat

**Goal:** Numbers that make visualisers feel like the music.

**Read:** [03-audio](../contracts/03-audio.md), [language](../design/language.md)

## Interfaces

```rust
pub struct Analyzer; impl Analyzer { pub fn new(sample_rate: u32, bars: usize) -> Self; pub fn frame(&mut self, samples: &[f32], dt: f32) -> &Frame; }
pub struct Frame { pub bars: Vec<f32>, pub wave: Vec<f32>, pub level: f32, pub low: f32, pub beat: f32 }   // all 0..=1; beat decays after a hit
```

## Tests first

- `tone_lights_the_right_bar` for 60 Hz, 440 Hz, 5 kHz.
- `rises_fast_falls_slow`: attack within 2 frames, fall over 400 to 700 ms, independent of the frame rate.
- `quiet_and_loud_fill_the_same_range` after 3 s.
- `click_track_gives_beats`: 120 BPM clicks give 2 hits per second, silence gives none.
- `silence_returns_to_zero`.

## Build

- 2 048-sample window, a second one of 4 096 for bass, bars spaced by pitch from 50 Hz to 10 kHz.
- sympHH's `visualizer.rs` may be ported with its notice.

## Verify

```sh
cargo test -p au-dsp --locked --test spectrum
```

## Done when

- One frame costs under 0.3 ms in release.

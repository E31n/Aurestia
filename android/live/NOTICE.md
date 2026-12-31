# sympHH visualizers

Copyright (c) Ichi-Kawaii. Licensed under [GPL-3.0-only](https://github.com/symphh-rs/symphh-player/blob/efaa08aedb574ea958160dc83150cf071dd6be4a/LICENSE).

The Android Compose implementations in `SpectrumMotion.kt`, `SpectrumResponse.kt` and `SpectrumPainter.kt` adapt
parts of [sympHH](https://github.com/symphh-rs/symphh-player) at commit
`efaa08aedb574ea958160dc83150cf071dd6be4a`.

- [src/app.rs](https://github.com/symphh-rs/symphh-player/blob/efaa08aedb574ea958160dc83150cf071dd6be4a/src/app.rs) supplies the mirrored Ring contour, cover pulse, energy-dependent rotation, Bars proportions and Wave layer response. Android projects FFT magnitudes onto fixed harmonics in place of the PCM scope.
- [src/drawing.rs](https://github.com/symphh-rs/symphh-player/blob/efaa08aedb574ea958160dc83150cf071dd6be4a/src/drawing.rs) supplies the delayed Halo layers, their smoothing and radial scaling, and the segmented LED meter proportions.

`SpectrumResponse.kt` also adapts the analyzer's quick and calm fall curves and peak hold from
[symphh-engine, src/visualizer.rs at a54bbb09686471498ae9dc3f17c46cf7387d9b5f](https://github.com/symphh-rs/symphh-engine/blob/a54bbb09686471498ae9dc3f17c46cf7387d9b5f/src/visualizer.rs)
([GPL-3.0-only](https://github.com/symphh-rs/symphh-engine/blob/a54bbb09686471498ae9dc3f17c46cf7387d9b5f/Cargo.toml)).
Android samples the normalized 66 Hz response by elapsed time and retains the existing tap's gain.

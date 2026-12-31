# sympHH visualizers

Copyright (c) Ichi-Kawaii. Licensed under [GPL-3.0-only](https://github.com/symphh-rs/symphh-player/blob/efaa08aedb574ea958160dc83150cf071dd6be4a/LICENSE).

The Android Compose implementations in `SpectrumMotion.kt` and `SpectrumPainter.kt` adapt
parts of [sympHH](https://github.com/symphh-rs/symphh-player) at commit
`efaa08aedb574ea958160dc83150cf071dd6be4a`.

- [src/app.rs](https://github.com/symphh-rs/symphh-player/blob/efaa08aedb574ea958160dc83150cf071dd6be4a/src/app.rs) supplies the mirrored Ring contour, cover pulse, Bars proportions and Wave layer response. Android projects FFT magnitudes onto fixed harmonics in place of the PCM scope.
- [src/drawing.rs](https://github.com/symphh-rs/symphh-player/blob/efaa08aedb574ea958160dc83150cf071dd6be4a/src/drawing.rs) supplies the delayed Halo layers, their smoothing and radial scaling, and the segmented LED meter proportions.

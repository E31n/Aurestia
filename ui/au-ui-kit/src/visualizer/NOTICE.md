# sympHH

The visualizer in this folder adapts source by Ichi-Kawaii from sympHH, licensed
under GPL-3.0-only.

- [symphh-player, src/app.rs](https://github.com/symphh-rs/symphh-player/blob/efaa08aedb574ea958160dc83150cf071dd6be4a/src/app.rs) supplies the Ring contour, inner echo and rounded Spokes.
- [symphh-player, src/drawing.rs](https://github.com/symphh-rs/symphh-player/blob/efaa08aedb574ea958160dc83150cf071dd6be4a/src/drawing.rs) supplies the delayed Halo, beat-driven Dots and hidden-line drawing for Ridges.
- [symphh-engine, src/visualizer.rs](https://github.com/symphh-rs/symphh-engine/blob/a54bbb09686471498ae9dc3f17c46cf7387d9b5f/src/visualizer.rs) supplies the closed curve, smoothing, history sampling and ridge shape.

Aurestia adapts the geometry to its shared audio frame, theme, reduced motion
settings and resizable player and home widgets. The radial response uses the
engine’s 66 Hz timing with normalized levels from Aurestia. Rotation, colour
drift and the movement of the backdrop follow the energy curves in `app.rs`.

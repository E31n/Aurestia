+++
id = "AUD-02"
title = "Audio output and devices"
milestone = "M1"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-04", "SPK-04"]
resources = ["crates/au-audio/src/output/", "crates/au-audio/tests/output.rs"]
requirements = ["R-PLY-01"]
+++

# AUD-02 · Audio output and devices

**Goal:** Samples reach the right device without clicks, and device changes are noticed.

**Read:** [03-audio](../contracts/03-audio.md)

## Interfaces

```rust
pub trait Sink: Send { fn start(&mut self, render: Box<dyn FnMut(&mut [f32], StreamInfo) + Send>) -> Result<StreamInfo, CoreError>; fn stop(&mut self); }
pub struct CpalSink; pub struct NullSink;      // NullSink runs on FakeRuntime and records what it was given
pub struct Resampler; impl Resampler { pub fn new(from: u32, to: u32, channels: usize) -> Self; pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>); pub fn latency_frames(&self) -> usize; }
pub fn devices() -> Vec<OutputDevice>;  pub fn watch() -> broadcast::Receiver<DeviceChange>;   // Changed, Lost(key), DefaultChanged(key)
```

## Tests first

- `resampler_is_clean`: 1 kHz at 44.1 → 48 kHz has distortion below -100 dB and exact length after latency.
- `resampler_keeps_joins`: a sine split into two inputs resamples without a step at the join.
- `null_sink_counts_underruns`.
- `same_device_same_key` after reconnecting and after a restart; two equal models with serial numbers differ.
- `device_kinds`: names containing "Headphones", "AirPods", "HDMI", "USB" map to the right `OutputKind`.

## Build

- Open the device at the file's rate when it supports it, otherwise resample with `rubato`.
- The callback takes samples from a lock-free ring buffer of 200 ms. On underrun: fade out, count, fade in.
- Windows device changes: use what SPK-04 found; if cpal does not report them, `IMMNotificationClient` in this module. `unsafe` is allowed for that alone, with a `SAFETY` comment.
- `key` comes from cpal's `Device::id()`, hashed because it can contain a Bluetooth address. `sample_rate_hz` is what the device really runs at.

## Verify

```sh
cargo test -p au-audio --locked --test output
```

## Done when

- Manual check on the owner's PC: play a tone, switch the default device, unplug headphones. The events are right.

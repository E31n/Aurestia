+++
id = "AUD-01"
title = "Decoder with exact trims"
milestone = "M1"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-04", "SPK-04"]
resources = ["crates/au-audio/src/decode/", "crates/au-audio/tests/decode.rs"]
requirements = ["R-PLY-01", "R-NRD-01"]
+++

# AUD-01 · Decoder with exact trims

**Goal:** Any supported file becomes clean samples, with encoder padding removed exactly.

**Read:** [03-audio](../contracts/03-audio.md), [quality](../quality.md)

## Interfaces

```rust
pub trait ByteSource: Read + Seek + Send { fn len(&self) -> Option<u64>; fn is_live(&self) -> bool; }
pub struct Decoder; impl Decoder { pub fn open(src: Box<dyn ByteSource>, hint: AudioFormat) -> Result<Self, CoreError>; pub fn format(&self) -> AudioFormat; pub fn frames(&self) -> Option<u64>;
    pub fn next(&mut self, out: &mut Vec<f32>) -> Result<Decoded, CoreError>; /* interleaved; Decoded::{Frames(n), End} */ pub fn seek(&mut self, ms: u32) -> Result<u32, CoreError>; }
```

## Tests first

- `gapless_flac_is_sample_exact`: the two halves of the sine fixture have exactly the original frames, error under 1e-4.
- `gapless_lossy`: MP3 (LAME), Opus (pre-skip), Vorbis and AAC with `iTunSMPB` lose the padding; joined length within 1 ms.
- `seek_is_exact`: seeking to 1 234 ms and decoding gives the same samples as decoding from the start and skipping, for every format.
- `damaged_packets_are_skipped`: a file with 5 % garbage bytes still plays to its end.
- `unsupported_is_named`: HE-AAC returns `Unsupported`, not noise.

## Build

- Symphonia 0.6 plus the Opus decoder SPK-04 chose. Copy the call patterns from its report.
- Seeking in MP3 without an index: scan once and keep the frame table.
- `format()` reports what is really in the file, for stats for nerds.

## Verify

```sh
cargo test -p au-audio --locked --test decode
```

## Done when

- All formats in the fixture folder pass.

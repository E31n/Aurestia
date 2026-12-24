+++
id = "SPK-04"
title = "Spike: decoding, gapless joins, Opus, time-stretching"
milestone = "M0"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-01"]
resources = ["spikes/SPK-04/", "plan/spikes/SPK-04.md"]
requirements = ["R-PLY-01"]
+++

# SPK-04 · Spike: decoding, gapless joins, Opus, time-stretching

**Goal:** Prove the desktop audio path end to end and choose its two undecided crates.

**Read:** [03-audio](../contracts/03-audio.md), [dependencies](../dependencies.md), [spike reports](../spikes/README.md)

## Tests first

- Two halves of one continuous sine, decoded and joined: FLAC has exactly the original sample count and a maximum error under 1e-4. MP3 (LAME tag) and Opus (pre-skip) join within 1 ms and without a click.
- Opus: `opus-pure` and `opus-decoder` decode a 60 s 160 kbps file; compare with `ffmpeg` output (signal-to-noise at least 60 dB) and measure speed.
- Stretching to 0.75× and 1.5× keeps a 440 Hz tone within 3 cents, and a click track free of doubled clicks.
- 10 minutes of playback through cpal with no underrun while another process uses all cores.

## Build

- `spikes/SPK-04/fixtures.sh` makes the test files with `ffmpeg`; FND-04 takes it over. `ffmpeg` writes no `iTunSMPB`: the script adds the tag itself.
- Symphonia 0.6 has a new API; note the calls for probing, seeking and trimming.
- AAC: read `iTunSMPB` and trim by hand. Record what happens without the tag.
- Try both stretchers on WASM as well: `signalsmith-stretch` is C++, `timestretch` is Rust.
- Check what cpal 0.18 reports when the default device changes or disappears on Windows.

## Verify

```sh
cargo run --release --manifest-path spikes/SPK-04/Cargo.toml
```

## Done when

- One Opus decoder and one stretcher chosen, with numbers.
- AUD-01, AUD-02 and DSP-04 can copy working calls from the report.

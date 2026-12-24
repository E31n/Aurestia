+++
id = "FND-04"
title = "Fakes and fixtures"
milestone = "M0"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-03"]
resources = ["crates/au-testkit/", "crates/au-store/src/db/", "crates/au-net/src/http/"]
requirements = ["R-Q-01"]
+++

# FND-04 · Fakes and fixtures

**Goal:** Any crate or screen can be built and tested without the real thing behind it.

**Read:** [01-core](../contracts/01-core.md), [02-provider](../contracts/02-provider.md), [03-audio](../contracts/03-audio.md), [04-engine](../contracts/04-engine.md), [quality](../quality.md)

## Interfaces

```rust
pub struct FakeRuntime;   impl FakeRuntime { pub fn new() -> Arc<Self>; pub fn advance_ms(&self, ms: u64); pub fn run_until_idle(&self); }
pub struct FakeProvider;  impl FakeProvider { pub fn with(tracks: Vec<RemoteTrack>) -> Self; pub fn latency(self, ms: u64) -> Self; pub fn fail_next(&self, e: CoreError); pub fn go_offline(&self, on: bool); pub fn calls(&self) -> Vec<String>; }
pub struct FakeAudio;     impl FakeAudio { pub fn emit(&self, e: AudioEvent); /* to whoever `start` named */ pub fn calls(&self) -> Vec<AudioCall>; pub fn finish_current(&self); }
pub struct FakeEngine;    impl FakeEngine { pub fn new() -> Arc<Self>; pub fn set_playback(&self, s: PlaybackSlice); /* one setter per slice */ pub fn set_frame(&self, instance: &str, f: WidgetFrame); pub fn answer(&self, q: Query, r: QueryResult); pub fn intents(&self) -> Vec<Intent>; pub fn notice(&self, n: Notice); pub fn request(&self, r: UiRequest); }
pub struct FakePlatform;  impl FakePlatform { pub fn set_network(&self, n: Network); pub fn set_battery(&self, b: Option<Battery>); pub fn warn(&self, w: Vec<SystemWarning>); pub fn choose(&self, path: &str, bytes: Vec<u8>); }   // secrets in memory
pub struct FakeFiles;     impl FakeFiles { pub fn new() -> Arc<Self>; pub fn fill_up(&self, on: bool); }                                    // in memory; a full disk on request
pub fn library(seed: u64, tracks: usize) -> Vec<RemoteTrack>;            // believable, invented names; ~8 % compilations, ~5 % CJK, ~3 % missing tags
pub mod audio_files { pub fn sine(freq: f32, secs: f32, rate: u32) -> Vec<f32>; pub fn wav(samples: &[f32], rate: u32, ch: u16) -> Vec<u8>; pub fn fixture(name: &str) -> PathBuf; }
pub struct FixtureServer; impl FixtureServer { pub async fn start(routes: Vec<Route>) -> Self; pub fn url(&self) -> String; pub fn requests(&self) -> Vec<Recorded>; }   // native only; supports Range, delay, cut-off
```

## Tests first

- `virtual_time`: a task sleeping 10 minutes finishes after `advance_ms(600_000)`, with no real delay.
- `library_is_deterministic`: same seed gives equal output; 50 000 tracks generate in under 2 s.
- `fake_audio_reports_loads`: `load` then `finish_current` yields `Loaded`, `Started`, `Ended` with the right token.
- `server_serves_ranges`: `bytes=100-199` answers 206 with exactly 100 bytes; `cut_after(500)` drops the connection after 500 bytes.

## Build

- Audio fixtures in `fixtures/audio/`, made once with `ffmpeg` and committed (total under 400 KB): one continuous 3 s 440 Hz sine cut into two files as FLAC, MP3 (LAME), Opus, Vorbis, AAC, plus a 24-bit/96 kHz FLAC. The script that makes them is `fixtures/make.sh`; take over the one of SPK-04 if it is there. `ffmpeg` writes no `iTunSMPB`, so the script adds that tag itself and reads it back.
- `au_store::Db` and `au_net::Net` exist as empty, cloneable types, so `au-engine` compiles before LIB-01 and SRC-01 fill them.
- Fakes record calls in order. They never panic on unexpected calls; they return `Unsupported`.

## Verify

```sh
cargo test -p au-testkit --locked
```

## Done when

- Every trait in `au-contracts` has a fake.

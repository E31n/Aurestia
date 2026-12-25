+++
id = "ENG-09"
title = "Version and quality choice"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-05"]
resources = ["crates/au-engine/src/policy/", "crates/au-engine/tests/policy.rs"]
requirements = ["R-NET-01", "R-LIB-05"]
+++

# ENG-09 · Version and quality choice

**Goal:** Always the best version for where you are, without wasting mobile data.

**Read:** [04-engine](../contracts/04-engine.md), [01-core](../contracts/01-core.md)

## Interfaces

```rust
pub fn choose(track: &Track, env: &PlayEnv) -> Option<Choice>;    // PlayEnv { network: Network, prefer: Option<VersionId>, wifi: Quality, metered: Quality, offline_sources: Vec<SourceId> }
pub struct Choice { pub version: VersionId, pub request: StreamRequest, pub transcoded: bool }
```

## Tests first

- `table_of_choices`: at least 30 rows covering local, downloaded, lossless server, MP3 server, offline, metered, pinned version.
- `local_beats_everything`, even on Wi-Fi with a better server file, unless the user pinned another version.
- `metered_caps_only_streams`.
- `no_upscaling`: a 128 kbps MP3 is never transcoded to 192.
- `network_change_mid_song` keeps the current stream and affects the next.

## Build

- Call `playback::look_again` when the network or a quality setting changes.
- Pure functions. The handler in ENG-05 calls them.

## Verify

```sh
cargo test -p au-engine --locked --test policy
```

## Done when

- The table is complete and readable.

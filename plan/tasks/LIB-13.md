+++
id = "LIB-13"
title = "Downloads and playback cache"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["LIB-06", "SRC-01"]
resources = ["crates/au-library/src/offline/", "crates/au-library/tests/offline.rs"]
requirements = ["R-OFF-01", "R-OFF-02"]
+++

# LIB-13 · Downloads and playback cache

**Goal:** Chosen music is always there; recent music usually is.

**Read:** [02-provider](../contracts/02-provider.md), [05-store](../contracts/05-store.md), [04-engine](../contracts/04-engine.md)

## Interfaces

```rust
pub struct Offline; impl Offline { pub fn enqueue(&self, versions: Vec<VersionId>, q: Quality); pub fn cancel(&self, v: VersionId); pub fn remove(&self, v: Vec<VersionId>); pub fn local_path(&self, v: VersionId) -> Option<String>;
    pub fn offer_cache(&self, v: VersionId, file: String); pub fn items(&self) -> watch::Receiver<Vec<DownloadItem>>; }
```

## Tests first

- `resumes_after_restart` with a range request from the last byte.
- `restarts_when_file_changed` (different ETag or length).
- `full_disk_pauses_with_reason` and keeps 1 GB free.
- `downloaded_plays_offline`: the version order puts it first.
- `cache_respects_limit_and_pins`: raising a cached song to a download copies nothing.
- `metered_network_waits` unless the user said otherwise.

## Build

- Three downloads at once. Write to `.part`, check the length, then rename. All through `Files` ([01-core](../contracts/01-core.md#platform)), so it works in the browser too.
- File names: `Artist/Album/01 Title.ext`, safe on Windows, at most 180 characters.
- Tagging the finished file is SRC-04, called through a hook.

## Verify

```sh
cargo test -p au-library --locked --test offline
```

## Done when

- Tests pass with `FixtureServer` cutting the connection at random points.

+++
id = "LIB-10"
title = "Background sync of sources"
milestone = "M2"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["LIB-09", "LIB-06"]
resources = ["crates/au-library/src/sync/", "crates/au-library/tests/sync.rs"]
requirements = ["R-LIB-01", "R-LIB-02"]
+++

# LIB-10 · Background sync of sources

**Goal:** Sources keep themselves up to date without getting in the way.

**Read:** [02-provider](../contracts/02-provider.md), [architecture](../architecture.md)

## Interfaces

`SyncWorker::new(db, rt, providers: Arc<dyn Providers>, reading: Option<…>, likes: Option<…>)`, with `request(source, full)`, `states() -> watch::Receiver<Vec<(SourceId, SourceState)>>`, `set_enabled(source, on)`.

## Tests first

- `one_scan_per_source_two_at_once`.
- `enabling_is_instant`: hidden tracks come back without a scan.
- `offline_source_retries_later`: 1, 5, 15, then 60 minutes; coming back online triggers at once.
- `playback_has_priority`: while audio is loading, scanning pauses between batches.
- `needs_login_stops_retrying` until the secret changes.

## Build

- Local folders: on change events and at start. Servers: every 30 minutes and on focus after 10 minutes away.
- A source removed while scanning stops within one batch.

## Verify

```sh
cargo test -p au-library --locked --test sync
```

## Done when

- Tests pass with three fake sources at different speeds.

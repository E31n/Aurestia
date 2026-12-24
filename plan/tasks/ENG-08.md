+++
id = "ENG-08"
title = "Sources handler"
milestone = "M2"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["ENG-07", "LIB-10"]
resources = ["crates/au-engine/src/handlers/sources/", "crates/au-engine/tests/sources.rs"]
requirements = ["R-SRC-01", "R-LIB-02"]
+++

# ENG-08 · Sources handler

**Goal:** Add, test, switch and remove sources from any screen.

**Read:** [04-engine](../contracts/04-engine.md), [02-provider](../contracts/02-provider.md)

## Interfaces

`SourceIntent`, `SourcesSlice`, `Query::SearchSource`, `Query::RemoteCover`, starting the `SyncWorker`, and filling `Providers` from the `ProviderFactories` in the builder. `compose` registers the real ones, so this task needs no provider crate.

## Tests first

- `test_does_not_save_anything`.
- `untrusted_certificate_can_be_accepted`: `Certificate` in the test result, then adding with its fingerprint works.
- `add_saves_secret_first`: if the keychain fails, no source is created.
- `remove_deletes_secret_and_versions` and keeps likes. First scan, sync and downloads of the source are stopped and waited for, then its rows go; what still arrives late is refused quietly.
- `playing_song_ends_in_peace`: switching off or removing its source stops nothing that plays, but nothing new is loaded from there.
- `scan_can_be_cancelled` with `CancelScan`, without a notice.
- `live_search_asks_one_source`: a slow or failing one never holds up another, and a dropped query stops its request.
- `toggle_updates_lists_and_queue`: songs of a disabled source in the queue are skipped, not removed.
- `address_is_cleaned`: `music.example.com/` gets `https`; a trailing `/rest` or `/web` is removed; `http` outside the home network shows a warning.

## Build

- `SourceRepo` keeps the settings of the sources, `LibraryRepo::{set_enabled, remove_source}` switch and remove them.
- Secrets never enter a slice, a notice or a log.

## Verify

```sh
cargo test -p au-engine --locked --test sources
```

## Done when

- Works with `FakeProvider` factories.

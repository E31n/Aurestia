+++
id = "LIB-07"
title = "The database in the browser"
milestone = "M2"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["LIB-01", "LIB-02", "LIB-03", "SPK-02"]
resources = ["crates/au-store/src/db_web/", "crates/au-store/tests/web_db.rs"]
requirements = ["R-LIB-01"]
+++

# LIB-07 · The database in the browser

**Goal:** The same store works in a browser tab and survives closing it.

**Read:** [05-store](../contracts/05-store.md), [architecture](../architecture.md)

## Interfaces

`Db::open(DbLocation::Opfs(name))` with the same behaviour as on native.

## Tests first

With `wasm-pack test --headless --chrome` inside a worker, the one the engine runs in:
- `all_repository_tests_run_here_too`: the shared test functions of LIB-02 and LIB-03 pass.
- `data_survives_reload`, also when the worker is ended in the middle of a write.
- `journal_mode_is_read_back`: `TRUNCATE`; `sahpool` has no WAL.
- `second_tab_is_told`: opening the app twice gives a clear `Conflict`, not a broken database.
- `quota_exceeded_is_storage_full`.

## Build

- Follow [SPK-02](../spikes/SPK-02.md): `rusqlite` 0.44, `sqlite-wasm-rs` 0.7.1 with `wasm-bindgen`, `sqlite-wasm-vfs` 0.3.1 with `sahpool`. No WAL there.
- Firefox answered the spike's search in 14 ms for 19 of 20, the target is 10: measure the real one.
- `sahpool` allows one open connection per database; hold a Web Lock named `aurestia-db`.
- Only the page may ask for `navigator.storage.persist()`: PLT-06 does it and reports the answer.
- A long write gives way between its batches, so an intent waits 100 ms at most during a scan.

## Verify

```sh
wasm-pack test --headless --chrome crates/au-store -- --test web_db
```

## Done when

- 50 000 tracks import and search in the browser; numbers are in the summary.

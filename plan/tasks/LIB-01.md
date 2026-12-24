+++
id = "LIB-01"
title = "Database core and schema"
milestone = "M1"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-store/src/db/", "crates/au-store/migrations/", "crates/au-store/tests/db.rs"]
requirements = ["R-LIB-01"]
+++

# LIB-01 · Database core and schema

**Goal:** A fast, crash-safe SQLite database that every repository shares.

**Read:** [05-store](../contracts/05-store.md), [01-core](../contracts/01-core.md)

## Interfaces

`Db`, `DbConfig`, `DbLocation` exactly as in the contract, plus `Db::backup_to(path)` and `Db::integrity() -> Result<(), CoreError>`.

## Tests first

- `migrates_from_empty_and_is_idempotent`: opening twice leaves `user_version` at the newest number.
- `failed_migration_changes_nothing`: a broken extra migration rolls back completely; the old data still reads.
- `readers_do_not_block_on_writer`: 4 readers finish 1 000 reads while a 200 ms write transaction runs.
- `kill_during_write_keeps_last_commit`: a child process is killed in the middle of a batch; reopening passes `integrity()` and has every committed row.
- `corrupt_file_is_replaced`: a damaged database is moved aside, the newest good backup opens, and the caller is told.
- `journal_mode_is_read_back`: WAL for a file. `sqlite_is_new_enough`: 3.43 or later.
- `schema_matches_contract`: after migration 0001 alone, tables, columns and triggers equal the SQL block in `plan/contracts/05-store.md`.
- `ids_never_come_back`: delete the newest row of every table with `AUTOINCREMENT`, insert again, get a higher id.

## Build

- `0001_core.sql` is that SQL block, unchanged.
- One writer thread fed by a channel, one transaction per call. Readers are a small pool with `query_only=ON`.
- Closures get `&Connection` or `&Transaction`; results go back through a `oneshot`.
- `rusqlite::Error` maps to `CoreError`: full disk → `StorageFull`, corrupt → `Corrupt`, the rest `Internal`.
- Keep thread use behind a small `Executor` trait, so LIB-07 can swap in a single worker.
- Back up daily with `VACUUM INTO`, keep 3 files.
- Later cards may add columns and indexes in a migration of their own. Its file with its number is then among the card's `resources`.

## Verify

```sh
cargo test -p au-store --locked --test db
```

## Done when

- All tests pass 20 times in a row.

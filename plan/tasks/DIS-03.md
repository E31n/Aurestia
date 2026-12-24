+++
id = "DIS-03"
title = "Smart playlist rules"
milestone = "M5"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["LIB-02", "LIB-04", "LIB-05"]
resources = ["crates/au-library/src/smart/", "crates/au-library/tests/smart.rs", "crates/au-store/src/smart/"]
requirements = ["R-SMT-01"]
+++

# DIS-03 · Smart playlist rules

**Goal:** Playlists that fill themselves.

**Read:** [04-engine](../contracts/04-engine.md), [05-store](../contracts/05-store.md)

## Interfaces

`compile(&SmartRules) -> Result<Filter, CoreError>` and `run(filter, page)`; `RuleField::{Bpm, Key}` match only analysed songs.

## Tests first

- `every_field_with_every_allowed_operator`; others are `InvalidInput`.
- `text_is_never_sql`: quotes, `%`, `_`, `;`.
- `limit_with_sort` is stable; random order has a daily seed.
- `in_playlist_cannot_loop`: A in B in A is refused.
- `fast`: 5 rules on 50 000 tracks under 30 ms in release.

## Build

- Parameters only, never text pasted into SQL. SQL lives in `au-store/src/smart/`.

## Verify

```sh
cargo test -p au-library --locked --test smart
```

## Done when

- A random test compares results with a plain loop over all tracks.

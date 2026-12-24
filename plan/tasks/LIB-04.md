+++
id = "LIB-04"
title = "State and settings repositories"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["LIB-01"]
resources = ["crates/au-store/src/state/", "crates/au-store/src/settings/", "crates/au-store/tests/state.rs"]
requirements = ["R-SYN-01", "R-BKM-01"]
+++

# LIB-04 · State and settings repositories

**Goal:** Remember likes, ratings, plays, bookmarks, settings, presets and profiles.

**Read:** [05-store](../contracts/05-store.md), [04-engine](../contracts/04-engine.md)

## Interfaces

`StateRepo` and `SettingsRepo` from the contract, plus `StateRepo::apply_remote(track, RemoteState)` that does not queue anything for sync.

## Tests first

- `play_counts_after_threshold`: half the track or 4 minutes, whichever is first, counts as a play; less than 30 s and then skipping counts as a skip.
- `history_is_newest_first_and_paged`.
- `streak_uses_local_days`: plays at 23:50 and 00:10 local time make a streak of 2.
- `settings_reject_bad_values`: a wrong type returns `InvalidInput` and keeps the old value. A stored value that is no longer valid reads as the default.
- `presets_keep_one_active`.

## Build

- `stats(range)` returns `StatsReport`; hours and days use the local time zone passed in by the caller.
- Settings are typed through `SettingKey`; unknown stored keys are ignored, not deleted.

## Verify

```sh
cargo test -p au-store --locked --test state
```

## Done when

- Every method in the contract table for these two repositories exists and is tested.

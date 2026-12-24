+++
id = "ENG-07"
title = "Library, query and settings handlers"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-04", "LIB-02", "LIB-03", "LIB-04", "SRC-11"]
resources = [
  "crates/au-engine/src/handlers/library/",
  "crates/au-engine/src/handlers/settings/",
  "crates/au-engine/src/query/",
  "crates/au-engine/tests/library.rs",
]
requirements = ["R-LIB-06", "R-LIB-04", "R-LIB-03"]
+++

# ENG-07 · Library, query and settings handlers

**Goal:** Screens can ask for any list and change any track.

**Read:** [04-engine](../contracts/04-engine.md), [05-store](../contracts/05-store.md)

## Interfaces

`LibraryIntent`, `SettingsIntent`, every `Query` without its own row in the table "Inside `au-engine`", `LibrarySlice`, `SettingsSlice`, and the `Library` trait of the contract.

## Tests first

- `every_own_query_answers` on a generated library, with `limit` capped at 500.
- `like_updates_list_and_player`: liking the playing song changes `PlaybackSlice` and raises `LibrarySlice.revision`. Liking 200 songs at once is one change.
- `live_result_can_be_liked`: a result of a live search is stored first, then liked, rated or added.
- `merge_and_split_follow_playback`: the playing song is merged into another one and plays on under the new id.
- `expand_targets`: album in disc order, artist by album year, folder recursive, liked by newest.
- `setting_change_reaches_listeners` once.
- `split_and_merge_version` update search as well.
- `bookmarks_add_edit_remove`.
- `today_is_local`: statistics use `Platform::utc_offset_min`.
- `plays_are_recorded_from_events`: one row in the history for every `PlayEnded`.

## Build

- `Query::Cover` goes to `Covers` from SRC-11, `Folder` to `LibraryRepo`, `Stats` and `Recent` to `StateRepo`.
- Reads go straight to the repositories. No caching here; the store is fast enough.
- The one `SearchRepo` of the app lives here: `warm()` in a task of its own at the start, and again after `ScanFinished` together with a new `LibrarySlice` (counts and `revision`). Single changes go through `reindex`.
- Before a like or rating is saved, `Hooks.likes.outgoing` names the entries for the servers. Change and entries go into the store together. LIB-11 provides the hook.

## Verify

```sh
cargo test -p au-engine --locked --test library
```

## Done when

- No query on a 50 000-track library takes over 20 ms in release.

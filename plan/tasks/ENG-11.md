+++
id = "ENG-11"
title = "Playlists handler"
milestone = "M2"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-07", "LIB-12"]
resources = ["crates/au-engine/src/handlers/playlists/", "crates/au-engine/tests/playlists.rs"]
requirements = ["R-SYN-02"]
+++

# ENG-11 · Playlists handler

**Goal:** Create and edit playlists, local or on a server.

**Read:** [04-engine](../contracts/04-engine.md)

## Interfaces

`PlaylistIntent` except `SaveSmart` (DIS-05), and a listener that pulls a source's playlists after each finished scan.

## Tests first

- `edit_shows_at_once_and_syncs_later`.
- `add_takes_any_target`: an album, a folder, a sorted list, results of a live search.
- `add_duplicate_asks`: a notice offers "Add anyway".
- `conflict_choice`: `KeepMine` and `TakeTheirs` both end in `Synced`.
- `scan_brings_new_server_playlists`.
- `read_only_playlist_is_copied` when the user edits it.

## Build

- New playlists are local unless the user picks a server.

## Verify

```sh
cargo test -p au-engine --locked --test playlists
```

## Done when

- Works with fakes.

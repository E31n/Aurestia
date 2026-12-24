+++
id = "ENG-10"
title = "Downloads handler"
milestone = "M2"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-07", "LIB-13", "SRC-04"]
resources = ["crates/au-engine/src/handlers/downloads/", "crates/au-engine/tests/downloads.rs"]
requirements = ["R-OFF-01", "R-OFF-03"]
+++

# ENG-10 · Downloads handler

**Goal:** Download an album with one intent and watch it finish.

**Read:** [04-engine](../contracts/04-engine.md)

## Interfaces

`DownloadIntent`, `DownloadsSlice`, and `local(version)`, which the player asks before streaming.

## Tests first

- `album_expands_and_skips_present`.
- `cancel_names_the_version`: of two versions of one song only that one stops; for a finished one the file goes too.
- `playlist_keeps_itself_downloaded`: new songs in a downloaded playlist download too.
- `finished_file_gets_tags_cover_lyrics`.
- `slice_updates_at_most_twice_a_second`.
- `downloaded_or_cached_plays_without_a_request`.
- `played_streams_are_kept`: `StreamStored` hands the file to the cache, unless it was transcoded for a metered network.

## Build

- "Downloaded" on an album is a wish that stays, not a one-time copy.

## Verify

```sh
cargo test -p au-engine --locked --test downloads
```

## Done when

- Works with fakes, including pause and resume.

+++
id = "LIB-02"
title = "Library repository"
milestone = "M1"
size = "L"
role = "developer"
review = "standard"
gate = "none"
depends = ["LIB-01"]
resources = ["crates/au-store/src/library/", "crates/au-store/tests/library.rs"]
requirements = ["R-LIB-03", "R-LIB-04", "R-LIB-05"]
+++

# LIB-02 · Library repository

**Goal:** Store and read tracks, albums, artists and folders from many sources as one library.

**Read:** [05-store](../contracts/05-store.md), [01-core](../contracts/01-core.md), [02-provider](../contracts/02-provider.md)

## Interfaces

`LibraryRepo` with the methods in the contract. Pages use `TrackPage`, `AlbumPage`, `ArtistPage`.

## Tests first

- `same_song_from_two_sources_is_one_track`: a local FLAC and a server MP3 with equal keys and 1 s difference give one track with two versions, FLAC first.
- `different_length_stays_apart`: equal keys, 9 s difference, two tracks.
- `deluxe_and_original_both_complete`: 10 shared recordings on two albums give 10 tracks, and both album pages list all of theirs.
- `disabled_source_hides_and_returns`: disabling hides its tracks from every list and count; enabling brings likes back.
- `next_source_speaks_for_itself`: a song is on the deluxe edition at source A and on the original at source B. Switching A off shows B's title, album, cover, year and gain; switching it on brings A's back. No rescan.
- `removing_source_keeps_what_the_user_touched`: a track that is liked, rated, bookmarked, played, in a playlist or in a queue stays with no versions; the others go. Reading it back does not fail.
- `known_lists_every_item` of a source with size and time.
- `compilation_is_one_album`: 12 artists, album artist "Various Artists", one album.
- `folder_listing_matches_disk`: `Music/A/B` returns its subfolders and direct tracks only.
- `paging_is_stable`: walking 50 000 tracks in pages of 200 yields every id exactly once for each sort key.

## Build

- `versions` are ordered as in `01-core.md`. The best version of an enabled source decides what `tracks` shows; one function renews it, called after every upsert, removal and switch.
- List queries read from covering indexes; no query touches more rows than it returns plus the count. Check with `EXPLAIN QUERY PLAN` in a test for the four main lists.
- `upsert` is one transaction per batch of 500.
- `bpm` and `key` are read from `analysis`, empty until M5.
- Sorting ignores leading "The", "A", "An" through `sort_title`; the store does not compute it.

## Verify

```sh
cargo test -p au-store --locked --test library
```

## Done when

- Importing 50 000 generated tracks takes under 20 s in a release test, and the first page of songs reads in under 10 ms.

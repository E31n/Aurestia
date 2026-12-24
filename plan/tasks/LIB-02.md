+++
id = "LIB-02"
title = "Library repository"
milestone = "M1"
size = "L"
role = "developer"
review = "standard"
gate = "none"
depends = ["LIB-01"]
resources = ["crates/au-store/src/library/", "crates/au-store/tests/library.rs", "crates/au-store/migrations/0002_lists.sql"]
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
- `deluxe_and_original_both_complete`: 10 shared recordings on two albums give 10 tracks, and both album pages list all of theirs, each with the numbers of that album.
- `every_case_of_songs_py`: the cases of `plan/tools/songs.py` give the same result here: a song twice on one album in every order of three sources, no numbers, two formats, renamed files and renamed albums, new tags in one source after the other, split, joined, expired and back, downloaded before online, found by its album. Random lives as in `life` there leave nothing the user did on a track without files, and real songs as in `real` stay one track each with their likes.
- `join_and_split`: joining keeps likes, ratings, plays, bookmarks and playlists of both; finished downloads stay, and of several waiting ones only the best version's goes on.
- `disabled_source_hides_and_returns`: disabling hides its tracks from every list and count; enabling brings likes back.
- `next_source_speaks_for_itself`: a song is on the deluxe edition at source A and on the original at source B. Switching A off shows B's title, album, artists, genres, cover, year and gain, and only those are found by the search; switching it on brings A's back. No rescan. A downloaded version of A does not count while A is off.
- `removing_source_keeps_what_the_user_touched`: a track that is liked, rated, bookmarked, trimmed, pinned, played, has own lyrics, or is in a playlist or in a queue stays with no versions; the others go, with their search rows. Reading it back does not fail.
- `known_lists_every_item` of a source with size and time.
- `compilation_is_one_album`: 12 artists, album artist "Various Artists", one album.
- `folder_listing_matches_disk`: `Music/A/B` returns its subfolders and direct tracks only.
- `paging_is_stable`: walking 50 000 tracks in pages of 200 yields every id exactly once for each sort key.
- `pages_meet_the_budget`: with 50 000 tracks in release, the first page answers in under 10 ms and the page at row 25 000 in under 20 ms, for each sort key.

## Build

- Follow the sections "Which song an item belongs to" and "What a song shows" to the letter. One function renews what a song shows, the row in `tracks_fts` included, in the same transaction. The fuzzy list of LIB-03 is told by whoever called.
- In SQL a comparison with a missing number is neither true nor false. Write `ifnull(…, 0)`.
- The four main lists read from indexes, without sorting in memory; look at `EXPLAIN QUERY PLAN` in a test. An `OFFSET` still walks over the rows it skips. That is fine as long as the budget holds.
- Indexes that turn out to be missing go into `0002_lists.sql`.
- `upsert` writes `version_state.seen` where the server says something. Play count and last play time of a server only ever raise ours.
- `upsert` is one transaction per batch of 500.
- `bpm` and `key` are read from `analysis`, empty until M5.
- Sorting ignores leading "The", "A", "An" through `sort_title`; the store does not compute it.

## Verify

```sh
cargo test -p au-store --locked --test library
```

## Done when

- Importing 50 000 generated tracks takes under 20 s in a release test, and the first page of songs reads in under 10 ms.

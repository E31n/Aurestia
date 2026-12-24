+++
id = "LIB-03"
title = "Search"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["LIB-01", "LIB-02", "LIB-04", "LIB-05"]
resources = ["crates/au-store/src/search/", "crates/au-store/tests/search.rs", "crates/au-store/src/library/", "crates/au-store/src/playlists/", "crates/au-store/tests/library/"]
requirements = ["R-LIB-06"]
+++

# LIB-03 · Search

**Goal:** Results while typing, forgiving typos, accents, word order and romanised Japanese.

**Read:** [05-store](../contracts/05-store.md), [04-engine](../contracts/04-engine.md), [quality](../quality.md)

## Interfaces

`SearchRepo::{search(text, limit) -> SearchHits, reindex(ids), warm()}`.

## Tests first

On a library of 50 000 generated tracks plus these additions:
- `prefix_and_any_order`: `kakeru yoa` finds "夜に駆ける" by YOASOBI.
- `accents_do_not_matter`: `bjork joga` finds "Jóga" by Björk.
- `typo_is_forgiven`: `radiohaed` ranks Radiohead first among artists.
- `exact_title_wins`: `one` ranks the song "One" above "One More Time".
- `lyrics_line_is_found`: a stored lyric line is returned as a `LyricHit` with its time.
- `odd_input_is_safe`: empty text, 5 000 characters, `"`, `*`, `NEAR(`, emoji: no error, no panic.
- `meets_budget`: p95 under 16 ms in release for 200 mixed queries.

## Build

- Two stages: FTS5 for candidates (each word quoted and used as a prefix), `nucleo-matcher` over an in-memory list of title + artist + album + `reading` for typos. Merge by score, exact matches first, then play count.
- The in-memory list is built by `warm()` in the background and patched by `reindex`. Before it is ready, only stage one answers.
- User text never reaches FTS5 syntax unescaped.
- The tests fill `reading` by hand. Users get it with LYR-04; until then Japanese songs are found by their own script and their album.
- The search tables hold no text. Hits are read from `tracks` and `lyrics` by track id, with the readers of LIB-02 and LIB-04 (`load_tracks`, `load_albums`, `load_artists`, `load_playlists`), so a song looks the same everywhere.
- The rows of `tracks_fts` are written by LIB-02 together with the song, those of `lyrics_fts` by LIB-06 together with the lyrics. The tests here fill them by hand. `reindex(ids)` brings the in-memory list up to date; hidden songs are not in it.
- Popular and liked tracks win ties.

## Verify

```sh
cargo test -p au-store --locked --release --test search
```

## Done when

- The budget test passes on the owner's PC; numbers are in the summary.

+++
id = "LYR-03"
title = "Finding the best lyrics"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["LYR-01", "LYR-02", "SRC-01", "SRC-02", "LIB-06"]
resources = ["crates/au-lyrics/src/pipeline/", "crates/au-lyrics/src/lrclib/", "crates/au-lyrics/tests/pipeline.rs"]
requirements = ["R-LYR-01"]
+++

# LYR-03 · Finding the best lyrics

**Goal:** The right lyrics, from the best place, looked up once.

**Read:** [08-lyrics](../contracts/08-lyrics.md), [05-store](../contracts/05-store.md)

## Interfaces

`Finder::find(track: &Track, ctx) -> FindResult { chosen: Option<LyricsDoc>, choices: Vec<LyricsChoice> }`, `Finder::choose(track, key)`, `Finder::search(track, artist, title) -> Vec<LyricsChoice>`, `Finder::set_text(track, Option<&str>)`.

## Tests first

- `better_sync_wins`: an embedded plain text loses to line sync from the server, which loses to word sync from lrclib.
- `choice_is_by_key`: the right one is taken, also when more results arrived meanwhile. `user_choice_is_kept`, and `own_text_wins`: pasted lyrics (LRC or plain) come before everything else until removed.
- `lrclib_match_rules`: 2 s tolerance; another artist's song with the same title is refused.
- `online_off_means_no_request`.
- `not_found_is_cached`; `instrumental_is_known`.
- `server_down_uses_the_rest`.

## Build

- Ask embedded, sidecar and server at once; ask lrclib only when no word sync was found.
- What is saved gets `StoredLyrics.lines` from the `LyricsDoc`: text and start of every line, no start when there is no sync. The search finds a line by them.
- lrclib: at most 1 request per song and 5 per minute in the background.

## Verify

```sh
cargo test -p au-lyrics --locked --test pipeline
```

## Done when

- Works with fixtures for all four places.

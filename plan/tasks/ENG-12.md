+++
id = "ENG-12"
title = "Lyrics handler"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-05", "LYR-03"]
resources = [
  "crates/au-engine/src/handlers/lyrics/",
  "crates/au-engine/tests/lyrics.rs",
]
requirements = ["R-LYR-01", "R-LYR-02", "R-LYR-05"]
+++

# ENG-12 · Lyrics handler

**Goal:** Lyrics are ready when the song starts.

**Read:** [04-engine](../contracts/04-engine.md), [08-lyrics](../contracts/08-lyrics.md)

## Interfaces

`LyricsIntent`, `LyricsSlice`. Switched layers are saved under `lyrics.layers`.

## Tests first

- `next_song_is_prepared`: the lyrics of the next track are looked up 20 s before the end.
- `late_answer_is_dropped`: results for a song that is no longer playing never appear.
- `readings_only_when_shown`.
- `offset_is_remembered_per_song`.
- `search_and_own_text`: results appear in `choices`; `Select` takes the one with that key, also when more arrived meanwhile; pasted text shows at once and survives a restart.

## Build

- Readings run in the background and are cached. LYR-04 to LYR-06 are not needed first: a layer nobody can fill yet is simply absent.

## Verify

```sh
cargo test -p au-engine --locked --test lyrics
```

## Done when

- Works with fakes.

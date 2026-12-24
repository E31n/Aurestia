+++
id = "ENG-12"
title = "Lyrics and theme handlers"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-05", "LYR-03", "LYR-04", "LYR-05", "LYR-06", "THM-01"]
resources = [
  "crates/au-engine/src/handlers/lyrics/",
  "crates/au-engine/src/handlers/theme/",
  "crates/au-engine/tests/lyrics_theme.rs",
]
requirements = ["R-LYR-01", "R-LYR-02", "R-LYR-05", "R-UI-01"]
+++

# ENG-12 · Lyrics and theme handlers

**Goal:** Lyrics and colours are ready when the song starts.

**Read:** [04-engine](../contracts/04-engine.md), [08-lyrics](../contracts/08-lyrics.md), [06-home](../contracts/06-home.md)

## Interfaces

`LyricsIntent`, `LyricsSlice`, `ThemeIntent`, `ThemeSlice`. Theme choices are saved under `theme.*`, switched layers under `lyrics.layers`.

## Tests first

- `next_song_is_prepared`: lyrics and palette of the next track are looked up 20 s before the end.
- `late_answer_is_dropped`: results for a song that is no longer playing never appear.
- `readings_only_when_shown`.
- `offset_is_remembered_per_song`.
- `search_and_own_text`: results appear in `choices`; `Select` takes the one with that key, also when more arrived meanwhile; pasted text shows at once and survives a restart.
- `theme_changes_once_per_album`: songs of one album do not flicker the theme.
- `system_mode_follows_the_system`.

## Build

- Readings and palettes run in the background and are cached.

## Verify

```sh
cargo test -p au-engine --locked --test lyrics_theme
```

## Done when

- Works with fakes.

+++
id = "THM-04"
title = "Colours that follow the album"
milestone = "M2"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-05", "THM-01"]
resources = ["crates/au-engine/src/handlers/theme/", "crates/au-engine/tests/theme.rs"]
requirements = ["R-UI-01"]
+++

# THM-04 · Colours that follow the album

**Goal:** The app takes its colours from the cover of the song that plays, calmly.

**Read:** [04-engine](../contracts/04-engine.md), [10-ui](../contracts/10-ui.md)

## Interfaces

`ThemeIntent`, `ThemeSlice`. Choices are saved under `theme.*`.

## Tests first

- `theme_changes_once_per_album`: songs of one album do not flicker the theme, and tokens and `backdrop` always change together, in one update.
- `next_song_is_prepared`: the palette of the next song is ready before it starts.
- `late_answer_is_dropped`: colours of a song that is no longer playing never appear.
- `neutral_stays_neutral`: with `Accent::Neutral` the tokens stay the same for every song, `backdrop` still follows; a fixed accent likewise.
- `system_mode_follows_the_system`, also while the app runs; a choice of the user wins.
- `no_cover_is_calm`: a song without a cover gets the colours of the app and no `backdrop`; nothing playing keeps the last ones.
- `choices_survive_a_restart`.

## Build

- Decode and count colours in the background, from the smallest size of the cover that is there; keep the palettes of the last 64 covers.
- The first tokens are there before the first window opens.

## Verify

```sh
cargo test -p au-engine --locked --test theme
```

## Done when

- Works with fakes.

+++
id = "UIX-20"
title = "Now Playing page and stats for nerds"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-02"]
resources = [
  "ui/au-ui-player/src/now_playing/",
  "ui/au-ui-player/src/nerds/",
  "ui/au-ui-player/i18n/en/now_playing.ftl",
  "ui/au-ui-player/tests/now_playing.rs",
  "ui/au-ui-player/tests/shots/now_playing/",
]
requirements = ["R-UI-02", "R-NRD-01"]
+++

# UIX-20 · Now Playing page and stats for nerds

**Goal:** A page worth leaving open, in several layouts.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [language](../design/language.md)

## Interfaces

View for `Player` with layouts Focus, Lyrics, Queue, Stage, Poster. Lyrics, queue and visualiser areas are slots filled through the registry (`Lyrics`, `Queue`, `Visualizer`), so this task does not wait for them.

## Tests first

- `layout_switch_keys` 1 to 5, and the choice is restored.
- `hidden_elements_stay_hidden` after a restart.
- `nerd_line`: `FLAC / 24 bit / 96 kHz / 2 914 kbps / Local`, then the output rate when it differs; unknown values are left out, not shown as 0; a transcoded stream says so.
- `bookmarks_show_on_the_seek_bar`: marks from `Query::Bookmarks`; `B` adds one at the current time.
- `long_titles_scroll` only when they do not fit, and not with reduced motion.
- Pictures of every layout at 1280 × 800 and 420 × 800.

## Build

- Background: the cover blurred once on the CPU per song, tinted with `scrim`.
- Song change: cover slides with `Smooth`, text crossfades.

## Verify

```sh
cargo test -p au-ui-player --locked --test now_playing
```

## Done when

- All layouts work with `FakeEngine`, also with nothing playing.

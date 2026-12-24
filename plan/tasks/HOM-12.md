+++
id = "HOM-12"
title = "Tiles: playing and library"
milestone = "M3"
size = "M"
role = "primary"
review = "standard"
gate = "none"
depends = ["HOM-10"]
resources = [
  "ui/au-ui-home/src/tiles/core/",
  "ui/au-ui-home/i18n/en/tiles_core.ftl",
  "ui/au-ui-home/tests/tiles_core.rs",
  "ui/au-ui-home/tests/shots/tiles_core/",
]
requirements = ["R-HOM-01"]
+++

# HOM-12 · Tiles: playing and library

**Goal:** The big right-hand group: now playing, queues, library, mixes, radio, playlists, sources, downloads.

**Read:** [lobby](../design/lobby.md), [06-home](../contracts/06-home.md), [04-engine](../contracts/04-engine.md)

## Interfaces

The eight tiles from the widget table that name HOM-12.

## Tests first

- `each_tile_in_each_state`: normal, empty, offline, long text, right-to-left text. One picture per tile.
- `now_playing_numbers`: songs left, progress, next two covers.
- `radio_has_two_halves`: left plays Vibe Radio from the current song, right shuffles everything.
- `mixes_tile` names the first entry of `Query::Mixes`.
- `sources_badge` appears when a source needs attention.
- `actions_can_be_changed` through the panel's `action`.

## Build

- Only `TileCx`. No colours or fonts of their own.

## Verify

```sh
cargo test -p au-ui-home --locked --test tiles_core
```

## Done when

- Every tile reads well at its smallest allowed size.

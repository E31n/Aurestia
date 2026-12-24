+++
id = "HOM-12"
title = "Built-in widgets: playing and library"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["HOM-15", "WGT-05", "WGT-06"]
resources = [
  "assets/widgets/now-playing/",
  "assets/widgets/queues/",
  "assets/widgets/library/",
  "assets/widgets/mixes/",
  "assets/widgets/radio/",
  "assets/widgets/playlists/",
  "assets/widgets/sources/",
  "assets/widgets/downloads/",
  "crates/au-widgets/tests/builtin_core.rs",
  "ui/au-ui-home/tests/builtin_core.rs",
  "ui/au-ui-home/tests/shots/builtin_core/",
]
requirements = ["R-HOM-01", "R-HOM-08", "R-HOM-10"]
+++

# HOM-12 · Built-in widgets: playing and library

**Goal:** The big right-hand block, made only from what users have too.

**Read:** [lobby](../design/lobby.md), [07-widgets](../contracts/07-widgets.md), [06-home](../contracts/06-home.md)

## Interfaces

The eight widgets of the table in `lobby.md` that name HOM-12, each a `widget.json` with its settings and versions for small and large tiles.

## Tests first

- `frames_in_every_state`: normal, nothing playing, empty library, offline, very long names, right-to-left text. Golden frames for each.
- `now_playing_grows`: at 30 × 14 only the essentials; at 80 × 40 cover, controls, volume and the next five songs.
- `radio_has_two_halves` with an action each.
- `sources_badge` appears when a source needs attention.
- `settings_change_the_content`: every setting has a test.
- One picture per widget at its smallest, default and largest size, and on a phone of 360 × 640, where the small tiles are 7.5 units high: at least two lines or a number with its label, nothing cut.
- `every_widget_has_an_emblem` with at least one moving layer.

## Build

- Blocks only, no script and no Rust. If something cannot be done with blocks, stop and report which block is missing.
- No colours or fonts of their own.

## Verify

```sh
cargo test -p au-widgets --locked --test builtin_core
cargo test -p au-ui-home --locked --test builtin_core
```

## Done when

- `check` (WGT-06) finds no problem in any of them, so the builder can open them all.

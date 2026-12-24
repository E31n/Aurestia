+++
id = "UIX-25"
title = "Practice, ambient sounds, sleep timer, trims"
milestone = "M5"
size = "M"
role = "primary"
review = "standard"
gate = "none"
depends = ["UIX-20", "UIX-22", "HOM-13", "HOM-03"]
resources = [
  "ui/au-ui-player/src/practice/",
  "ui/au-ui-player/src/ambient/",
  "ui/au-ui-player/i18n/en/practice.ftl",
  "ui/au-ui-player/tests/practice.rs",
  "ui/au-ui-player/tests/shots/practice/",
  "ui/au-ui-home/src/tiles/ambient/",
  "ui/au-ui-home/tests/tile_ambient.rs",
  "assets/presets/",
]
requirements = ["R-PRA-01", "R-AMB-01", "R-PLY-07", "R-PLY-05"]
+++

# UIX-25 · Practice, ambient sounds, sleep timer, trims

**Goal:** Learn a song line by line, or fall asleep to rain.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md), [lobby](../design/lobby.md)

## Interfaces

Practice bar for the lyrics view, view for `Ambient`, lobby tile `ambient`, sleep timer menu, trim editor.

## Tests first

- `two_lines_make_a_loop`: click, `Shift`+click; handles fine-tune by 10 ms.
- `speed_and_pitch_keys`: `[`, `]`, `-`, `=`.
- `ambient_mix`: several sounds, each with its own level; works while music is paused.
- `ambient_tile_in_each_state`.
- `trim_preview` plays 2 s around each marker.
- `sleep_timer_shows_time_left`.

## Build

- The trim editor is a time bar with two handles and "set to now". No waveform.
- Add the `ambient` tile to at least two built-in presets.

## Verify

```sh
cargo test -p au-ui-player --locked --test practice
cargo test -p au-ui-home --locked --test tile_ambient
```

## Done when

- Works with `FakeEngine`.

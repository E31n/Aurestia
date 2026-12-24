+++
id = "UIX-25"
title = "Practice, ambient sounds, sleep timer, trims"
milestone = "M5"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-20", "UIX-22", "HOM-13", "HOM-03"]
resources = [
  "ui/au-ui-player/src/practice/",
  "ui/au-ui-player/src/ambient/",
  "ui/au-ui-player/i18n/en/practice.ftl",
  "ui/au-ui-player/tests/practice.rs",
  "ui/au-ui-player/tests/shots/practice/",
  "assets/presets/",
  "assets/widgets/ambient/",
  "crates/au-widgets/tests/builtin_ambient.rs",
  "ui/au-ui-home/tests/builtin_ambient.rs",
  "ui/au-ui-home/tests/shots/builtin_ambient/",
]
requirements = ["R-PRA-01", "R-AMB-01", "R-PLY-07", "R-PLY-05"]
+++

# UIX-25 · Practice, ambient sounds, sleep timer, trims

**Goal:** Learn a song line by line, or fall asleep to rain.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md), [lobby](../design/lobby.md)

## Interfaces

Practice bar for the lyrics view, view for `Ambient`, built-in widget `ambient` (blocks only, like those of HOM-13), sleep timer menu, trim editor.

## Tests first

- `two_lines_make_a_loop`: click, `Shift`+click; handles fine-tune by 10 ms.
- `speed_and_pitch_keys`: `[`, `]`, `-`, `=`.
- `ambient_mix`: several sounds, each with its own level; works while music is paused.
- `ambient_widget`: a switch and a level for each chosen sound; frames and pictures at three sizes.
- `trim_preview` plays 2 s around each marker.
- `sleep_timer_shows_time_left`.

## Build

- The trim editor is a time bar with two handles and "set to now". No waveform.
- Add the `ambient` widget to at least two built-in presets.

## Verify

```sh
cargo test -p au-ui-player --locked --test practice
cargo test -p au-widgets --locked --test builtin_ambient
cargo test -p au-ui-home --locked --test builtin_ambient
```

## Done when

- Works with `FakeEngine`.

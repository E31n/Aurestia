+++
id = "AND-09"
title = "Block renderer on Android"
milestone = "M4"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["AND-08", "HOM-12", "HOM-13", "WGT-04", "AND-07"]
resources = ["android/home-blocks/"]
requirements = ["R-HOM-06", "R-HOM-08"]
+++

# AND-09 · Block renderer on Android

**Goal:** Every widget works on the phone without being written again.

**Read:** [07-widgets](../contracts/07-widgets.md), [06-home](../contracts/06-home.md), [language](../design/language.md)

## Interfaces

`Blocks(frame: WidgetFrame)` in Compose.

## Tests first

- `every_block_every_field`, with the frames HOM-15 uses.
- `live_values_move_between_frames`.
- `sliders_and_toggles`, with touch targets of at least 48 dp.
- `emblems_and_ornaments_move` without recomposing the tile.
- `built_in_widgets_in_every_state`: the golden frames of HOM-12 and HOM-13 draw without a warning.
- `samples_look_right` in all seven skins.
- `unknown_block_is_empty_space`.

## Build

- Only drawing. Everything else about widgets happens in the core. `spectrum` and `lyric` come from `:live`.

## Verify

```sh
cd android && ./gradlew :home-blocks:testDebugUnitTest
```

## Done when

- 60 fps with the default lobby on a mid-range phone, or measured on the emulator and marked as such.

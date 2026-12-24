+++
id = "AND-09"
title = "Android lobby tiles and script widgets"
milestone = "M4"
size = "M"
role = "primary"
review = "standard"
gate = "none"
depends = ["AND-08", "HOM-15", "WGT-04", "THM-03"]
resources = ["android/home-tiles/"]
requirements = ["R-HOM-01", "R-HOM-06"]
+++

# AND-09 · Android lobby tiles and script widgets

**Goal:** Every built-in tile and every user widget, on the phone.

**Read:** [lobby](../design/lobby.md), [07-widgets](../contracts/07-widgets.md), [06-home](../contracts/06-home.md)

## Interfaces

All tiles from the widget table except `ambient` (AND-14), and `ScriptTile`.

## Tests first

- `each_tile_in_each_state`, as on desktop.
- `widget_layout_golden`: the 25 trees of HOM-15 place every node within 0.1 units.
- `press_reaches_the_script`.
- `spectrum_node_is_native`.

## Build

- Only `TileScope`. No colours or fonts of their own.

## Verify

```sh
cd android && ./gradlew :home-tiles:testDebugUnitTest
```

## Done when

- The sample widgets look right in all skins.

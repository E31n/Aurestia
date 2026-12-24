+++
id = "HOM-13"
title = "Tiles: live and small ones"
milestone = "M3"
size = "M"
role = "primary"
review = "standard"
gate = "none"
depends = ["HOM-10", "LYR-01", "DSP-07"]
resources = [
  "ui/au-ui-home/src/tiles/live/",
  "ui/au-ui-home/i18n/en/tiles_live.ftl",
  "ui/au-ui-home/tests/tiles_live.rs",
  "ui/au-ui-home/tests/shots/tiles_live/",
]
requirements = ["R-HOM-01", "R-HOM-07"]
+++

# HOM-13 · Tiles: live and small ones

**Goal:** The parts that make the lobby feel alive: lyric bubble, news, ring, chips, clock, visualiser, HUD.

**Read:** [lobby](../design/lobby.md), [06-home](../contracts/06-home.md), [04-engine](../contracts/04-engine.md), [08-lyrics](../contracts/08-lyrics.md)

## Interfaces

The tiles from the widget table that name HOM-13.

## Tests first

- `bubble_speaks_the_current_line` and changes exactly at the line's start; without lyrics it greets by time of day.
- `news_rotates_every_8_s`, stops under the pointer, and shows its position.
- `ring_modes`: song progress, minutes today, day streak.
- `hide_panels_and_back`: the eye hides everything but itself; any tap brings it back.
- `next_preset_button`.
- `hud_battery_only_on_battery_devices`, from `SystemSlice.battery`.

## Build

- The bubble types its line in over 180 ms; instantly with reduced motion.
- "Hide panels" and "next preset" live here; the first is only a UI state, the second sends `Apply`.

## Verify

```sh
cargo test -p au-ui-home --locked --test tiles_live
```

## Done when

- Every tile reads well at its smallest allowed size.

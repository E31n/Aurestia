+++
id = "AND-08"
title = "Android lobby"
milestone = "M4"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["AND-03", "HOM-01", "HOM-19", "DSN-01"]
resources = ["android/home-stage/", "crates/au-ffi/src/home/"]
requirements = ["R-HOM-01", "R-HOM-02", "R-HOM-07"]
+++

# AND-08 · Android lobby

**Goal:** The same lobby on the phone, with depth when it is moved.

**Read:** [06-home](../contracts/06-home.md), [lobby](../design/lobby.md), [language](../design/language.md)

## Interfaces

`Lobby(home: HomeSlice, blocks: BlockDrawer)`: scene, effects, hero, tiles in their skin. `au-ffi::home` gives Kotlin `solve`, `to_canvas`, `snap` and `ResolvedSkin::tile` from the core. Actions go out as `HomeIntent::Act`; the command `home.hideTiles` works as on the desktop.

## Tests first

- `rects_match_golden`: every tile of `layout.json` within 1 px.
- `every_style_field_changes_the_picture`.
- `actions_reach_the_app`: tap, double tap, long press.
- `gyro_moves_only_scene_and_hero`, is smoothed, and rests at the angle the phone is held.
- `portrait_and_landscape_switch_layouts`, also on foldables and tablets.
- `never_blank` for every `ArtState`.
- `living_art_answers`: a GIF loops and reacts by the rules of `au_home::react`; spots hit after scaling and flipping.
- `units_inside_a_tile` are at least 8 dp, press areas 48 dp where there is room, never over a neighbour.
- `talkback_reads_tiles_in_order`.

## Build

- Ordinary composables, placed by the numbers from the core.
- Gyro stops when the lobby is hidden, when power saving is on, or with reduced motion.
- Art through the core's `ArtState` paths; Coil only decodes. Frosted tiles with Haze; plain ones below Android 12.

## Verify

```sh
cd android && ./gradlew :home-stage:testDebugUnitTest
```

## Done when

- Pictures next to the desktop ones look the same.

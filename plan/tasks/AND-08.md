+++
id = "AND-08"
title = "Android lobby stage"
milestone = "M4"
size = "L"
role = "primary"
review = "deep"
gate = "none"
depends = ["AND-03", "HOM-01", "DSN-01"]
resources = ["android/home-stage/"]
requirements = ["R-HOM-01", "R-HOM-02", "R-HOM-03", "R-HOM-07", "R-UI-04"]
+++

# AND-08 · Android lobby stage

**Goal:** The same lobby, corner for corner, tilting with the phone.

**Read:** [06-home](../contracts/06-home.md), [lobby](../design/lobby.md), [language](../design/language.md)

## Interfaces

`LobbyStage(home: HomeSlice, tiles: TileRegistry)`, `TileScope` with the drawing calls of `TileCx`, scene, hero and effects.

## Tests first

- `corners_match_golden`: every panel within 1 px of `projection.json`.
- `hit_test_matches` at 50 random points.
- `gyro_moves_only_the_camera`, is smoothed, and rests at the angle the phone is held.
- `portrait_and_landscape_switch_layouts`.
- `never_blank` for every `ArtState`.
- `talkback_reads_panels_in_order`.

## Build

- Groups are layers with `rotationY`, a camera distance and a transform origin; derive the values from the contract's formula and prove them with the golden test. If Compose's camera cannot match, use a 4 × 4 matrix.
- Gyro stops when the lobby is hidden, when power saving is on, or with reduced motion.
- Art through the core's `ArtState` paths; Coil only decodes.

## Verify

```sh
cd android && ./gradlew :home-stage:testDebugUnitTest
```

## Done when

- Pictures next to the desktop ones look the same.

+++
id = "AND-10"
title = "Android lobby editor and customise sheet"
milestone = "M4"
size = "M"
role = "primary"
review = "standard"
gate = "none"
depends = ["AND-08", "HOM-02"]
resources = ["android/home-editor/", "crates/au-ffi/src/home/"]
requirements = ["R-HOM-02", "R-HOM-03", "R-HOM-04", "R-HOM-05", "R-HOM-06"]
+++

# AND-10 · Android lobby editor and customise sheet

**Goal:** Rearrange and dress up the lobby with fingers.

**Read:** [lobby](../design/lobby.md), [06-home](../contracts/06-home.md), [07-widgets](../contracts/07-widgets.md)

## Interfaces

Edit mode and the Customise screen. `au-ffi::home` gives Kotlin `snap` and its guides from `au-home`.

## Tests first

- `drag_stays_on_the_plane` under the finger.
- `pinch_scales_the_hero`, two-finger drag moves it.
- `paste_link_flow` with every `ArtProblem`; sharing a link from the browser to Aurestia opens the same flow.
- `undo_redo`, `leave_with_changes_asks`, `never_locked_out`.
- `pack_opens_from_files` with its review.

## Build

- Handles are 48 dp. Haptic tick when snapping.

## Verify

```sh
cd android && ./gradlew :home-editor:testDebugUnitTest
```

## Done when

- Works with `FakeCore`.

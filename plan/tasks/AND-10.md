+++
id = "AND-10"
title = "Android lobby editing, tile settings, customise sheet"
milestone = "M4"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["AND-08", "HOM-02", "DSN-02"]
resources = ["android/home-editor/", "android/home-pickers/"]
requirements = ["R-HOM-02", "R-HOM-03", "R-HOM-04", "R-HOM-05", "R-HOM-09"]
+++

# AND-10 · Android lobby editing, tile settings, customise sheet

**Goal:** Rearrange and dress up the lobby with fingers.

**Read:** [lobby](../design/lobby.md), [06-home](../contracts/06-home.md), [07-widgets](../contracts/07-widgets.md)

## Interfaces

Edit mode, tile settings and the Customise screen in `:home-editor`. The pickers for data, actions, pages, playlists, icons, colours and fonts in `:home-pickers`, because the widget builder uses them too.

## Tests first

- `drag_and_resize_under_the_finger`, with a haptic tick when snapping.
- `pinch_scales_the_hero`, two-finger drag moves it.
- `tile_settings`: content, look and actions, with the same fields as on the desktop. Task one of DSN-02 works by touch.
- `paste_link_flow` with every `ArtProblem`; sharing a link from the browser to Aurestia opens the same flow.
- `reactions_by_touch`: draw the spot with a finger, pick clip, gesture, text, sound and action, try it.
- `undo_redo`, `leave_with_changes_asks`, `never_locked_out`.
- `pack_opens_from_files` with its review.

## Build

- Handles are 48 dp. Tile settings are a bottom sheet that leaves the tile visible.

## Verify

```sh
cd android && ./gradlew :home-editor:testDebugUnitTest :home-pickers:testDebugUnitTest
```

## Done when

- Works with `FakeCore`.

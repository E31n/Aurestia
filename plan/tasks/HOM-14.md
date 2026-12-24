+++
id = "HOM-14"
title = "Edit mode"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["HOM-10", "HOM-02"]
resources = [
  "ui/au-ui-home/src/editor/",
  "ui/au-ui-home/i18n/en/editor.ftl",
  "ui/au-ui-home/tests/editor.rs",
  "ui/au-ui-home/tests/shots/editor/",
]
requirements = ["R-HOM-04"]
+++

# HOM-14 · Edit mode

**Goal:** Rearranging the lobby feels like moving cards on a table.

**Read:** [lobby](../design/lobby.md), [06-home](../contracts/06-home.md), [10-ui](../contracts/10-ui.md)

## Interfaces

`editor::overlay` over the tiles, sending `HomeIntent::Edit`, `Undo`, `Redo`.

## Tests first

- `grabbed_point_stays_under_the_pointer` within 1 px, at any window size.
- `resize_from_edges_and_corners` respects the widget's smallest and largest size.
- `several_at_once`: rubber band, `Shift`+click, moving, deleting, aligning.
- `shelf`: search, live previews, drag onto the canvas; a double click puts it on a free spot.
- `block_outline_and_keep_at`.
- `size_preview`: phone, laptop, ultra-wide, and the other orientation.
- `keyboard_only`: select, nudge, resize, duplicate, delete, leave.
- `never_locked_out`: with every tile removed, settings still open by key, by palette and by holding the screen.
- `leave_with_changes_asks`.
- `too_small_for_a_finger`: a tile under 44 px on a phone of 360 × 640 is marked, with the reason. It is still allowed.
- `nothing_is_covered`: with any tile selected, no panel lies over it or its handles, at 1280 × 720 too.
- `first_change_makes_a_copy` when the slice says `copy_on_edit`, and says so. What could not be read is listed.

## Build

- Show guides from `snap`. `Alt` turns snapping off.
- `copy from the other` turns a landscape layout into a usable portrait one: same order, sizes fitted to the narrower canvas.

## Verify

```sh
cargo test -p au-ui-home --locked --test editor
```

## Done when

- Works with `FakeEngine` running the real `au-home::edit`.

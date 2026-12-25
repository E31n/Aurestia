+++
id = "HOM-14"
title = "Changing the lobby by hand"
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

# HOM-14 · Changing the lobby by hand

**Goal:** Rearranging the lobby feels like moving cards on a table.

**Read:** [lobby](../design/lobby.md#changing-it-by-hand), [06-home](../contracts/06-home.md), [10-ui](../contracts/10-ui.md)

## Interfaces

`editor::overlay` over the tiles, sending `HomeIntent::Edit`, `Undo`, `Redo`. No panel, no shelf, no sheet (ADR-66). What happens inside a tile is HOM-18, scene, character and all lobbies are HOM-16.

## Tests first

- `loose_and_fixed`: grip, `E`, double click on the sky; `Esc` and a click on the sky fix it. A press on a fixed tile still does what the tile does.
- `grabbed_point_stays_under_the_pointer` within 1 px, at any window size.
- `neighbours_make_room`, and go back when the tile leaves again before it is dropped.
- `resize_from_edges_and_corners` respects the widget's smallest and largest size.
- `several_at_once`: rubber band, `Shift`+click, moving, deleting.
- `the_hand`: cards of every widget with the user's own data, typing finds one, pulling one up makes a tile where it is dropped, throwing a tile down puts it back.
- `undo_chip` appears after a change, stays four seconds and undoes it.
- `keyboard_only`: select, nudge, resize, duplicate, delete, add, leave.
- `never_locked_out`: with every tile removed, settings still open by key, by palette and by holding the screen.
- `too_small_for_a_finger`: a tile under 44 px on a phone of 360 × 640 is marked, with the reason. It is still allowed.
- `nothing_is_covered`: chips and the hand never lie over the touched tile, at 1280 × 720 too.
- `first_change_makes_a_copy` when the slice says `copy_on_edit`, and says so in one line.

## Build

- Show guides from `snap`. `Alt` turns snapping off.
- The other orientation is filled from this one the first time: same order, sizes fitted to the narrower canvas.

## Verify

```sh
cargo test -p au-ui-home --locked --test editor
```

## Done when

- Works with `FakeEngine` running the real `au-home::edit`.

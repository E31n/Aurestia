+++
id = "HOM-14"
title = "Edit mode"
milestone = "M3"
size = "M"
role = "primary"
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

`EditorView` over the stage, sending `HomeIntent::Edit`, `Undo`, `Redo`.

## Tests first

- `drag_stays_on_the_plane`: the grabbed point stays under the pointer within 1 px while dragging on a tilted group.
- `resize_from_all_edges` respects the minimum size.
- `move_between_groups`.
- `group_controls`: tilt, side, distance.
- `add_from_shelf_and_delete`, both undoable.
- `keyboard_only`: select, nudge, resize, delete, leave.
- `never_locked_out`: with every panel removed, settings still open by key, by palette and by holding the screen.
- `leave_with_changes_asks`.

## Build

- Show guides from `snap`. `Alt` turns snapping off.
- Edit landscape and portrait separately, with a small preview of the other.

## Verify

```sh
cargo test -p au-ui-home --locked --test editor
```

## Done when

- Works with `FakeEngine` running the real `au-home::edit`.

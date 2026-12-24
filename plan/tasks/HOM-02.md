+++
id = "HOM-02"
title = "Lobby document and editing"
milestone = "M3"
size = "M"
role = "primary"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-home/src/doc/", "crates/au-home/src/edit/", "crates/au-home/tests/doc.rs", "crates/au-home/tests/edit.rs"]
requirements = ["R-HOM-04"]
+++

# HOM-02 · Lobby document and editing

**Goal:** Every change to the lobby is safe, reversible and the same on all platforms.

**Read:** [06-home](../contracts/06-home.md)

## Interfaces

`validate(&HomeDoc) -> Fixed { doc, notes }`, `migrate(Value) -> Result<HomeDoc, CoreError>`, `apply(&HomeDoc, &EditOp) -> Result<HomeDoc, EditError>`, `History { push, undo, redo, begin_drag, end_drag }`, `snap(layout, group, rect, free: bool) -> ([f32; 4], Vec<Guide>)`.

## Tests first

- `out_of_range_is_clamped_and_noted`; `too_many_panels_is_refused`.
- `unknown_widget_is_kept`.
- `newer_schema_opens_read_only`.
- `every_op_then_undo_is_identical` for 2 000 random operations.
- `drag_is_one_undo_step`.
- `snap_to_grid_and_neighbours`, with guides for the UI to draw.

## Build

- Pure functions, no clock and no random numbers; new ids come from the caller.

## Verify

```sh
cargo test -p au-home --locked --test doc --test edit
```

## Done when

- All tests pass on `wasm32-unknown-unknown` too.

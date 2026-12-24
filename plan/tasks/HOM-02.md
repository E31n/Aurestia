+++
id = "HOM-02"
title = "Lobby document and editing"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-home/src/doc/", "crates/au-home/src/edit/", "crates/au-home/tests/doc.rs", "crates/au-home/tests/edit.rs"]
requirements = ["R-HOM-04", "R-HOM-09"]
+++

# HOM-02 · Lobby document and editing

**Goal:** Every change to the lobby is safe, reversible and the same on all platforms.

**Read:** [06-home](../contracts/06-home.md)

## Interfaces

`open(Value) -> Result<Opened { doc, notes, copy_on_edit }, CoreError>` (`read_tolerant`, then migration, then `validate`), `validate(&HomeDoc) -> Fixed { doc, notes }`, `apply(&HomeDoc, &EditOp) -> Result<HomeDoc, EditError>`, `History { push, undo, redo, begin_drag, end_drag }`, `snap(layout, moving: &[&str], rect, free: bool) -> (Rect, Vec<Guide>)`, `place_free(layout, size) -> Point` (a free spot for a new tile).

## Tests first

- `out_of_range_is_clamped_and_noted`; `too_many_tiles_is_refused`.
- `unknown_widget_and_action_are_kept`; an unknown variant or effect is left out and named.
- `newer_or_incomplete_is_never_written_over`: `Opened.copy_on_edit` is set for a newer `schema` and for any document with parts left out; the original JSON stays as it was.
- `reactions_are_checked`: at most 24 per picture, spots inside 0 to 1, a line of text up to 120 characters, an action only on `Tap`, `Double` and `Hold`; the rest is clamped or left out and named.
- `every_op_then_undo_is_identical` for 2 000 random operations.
- `drag_is_one_undo_step`, also for several tiles.
- `snap_to_grid_neighbours_and_equal_gaps`, with guides for the screen to draw.
- `locked_tiles_do_not_move`.
- `style_overrides_survive_a_skin_change`.

## Build

- Pure functions, no clock and no random numbers; new ids come from the caller.

## Verify

```sh
cargo test -p au-home --locked --test doc --test edit
```

## Done when

- All tests pass on `wasm32-unknown-unknown` too.

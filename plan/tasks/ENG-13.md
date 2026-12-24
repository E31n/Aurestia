+++
id = "ENG-13"
title = "Lobby and widget handlers"
milestone = "M3"
size = "M"
role = "primary"
review = "deep"
gate = "none"
depends = ["ENG-07", "HOM-03", "HOM-04", "WGT-03", "SRC-13"]
resources = ["crates/au-engine/src/handlers/home/", "crates/au-engine/src/handlers/widgets/", "crates/au-engine/tests/home.rs"]
requirements = ["R-HOM-04", "R-HOM-05", "R-HOM-06"]
+++

# ENG-13 · Lobby and widget handlers

**Goal:** The lobby's brain: presets, edits, art, packs and widgets.

**Read:** [04-engine](../contracts/04-engine.md), [06-home](../contracts/06-home.md), [07-widgets](../contracts/07-widgets.md)

## Interfaces

`HomeIntent`, `HomeSlice`, `WidgetIntent`, `WidgetsSlice`, and the queries `ArtPreview`, `ExportPack`, `Blob`.

## Tests first

- `edits_are_saved_after_a_pause` of 800 ms, and at once on shutdown.
- `editing_a_builtin_makes_a_copy`.
- `art_problem_keeps_the_picture`.
- `import_needs_confirmation`: nothing is loaded or run before `ConfirmImport`.
- `broken_saved_document_falls_back` to the default preset, and the broken one is kept in a file.
- `widgets_mount_only_when_visible`.
- `blob_reads_only_our_files`: a path outside the app's own folders is `NotFound`.

## Build

- The active document is loaded before the first slice, so the lobby is right from the first frame.

## Verify

```sh
cargo test -p au-engine --locked --test home
```

## Done when

- Works with fakes.

+++
id = "ENG-13"
title = "Lobby and widget handlers"
milestone = "M3"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["ENG-07", "HOM-03", "HOM-04", "WGT-03", "SRC-13", "AUD-06"]
resources = ["crates/au-engine/src/handlers/home/", "crates/au-engine/src/handlers/widgets/", "crates/au-engine/tests/home.rs"]
requirements = ["R-HOM-04", "R-HOM-05", "R-HOM-06", "R-HOM-08"]
+++

# ENG-13 · Lobby and widget handlers

**Goal:** The lobby's brain: presets, edits, art, packs and widgets.

**Read:** [04-engine](../contracts/04-engine.md), [06-home](../contracts/06-home.md), [07-widgets](../contracts/07-widgets.md)

## Interfaces

`HomeIntent`, `HomeSlice`, `WidgetIntent`, `WidgetsSlice`, the queries `ArtPreview`, `ExportPack`, `WidgetCatalog`, `WidgetManifest`, `Blob`, and `AppData` (WGT-05) on top of `EngineCx`.

## Tests first

- `edits_are_saved_after_a_pause` of 800 ms, and at once on shutdown.
- `editing_a_builtin_makes_a_copy`, and so does the first change of a newer lobby or one with parts left out. The original JSON stays byte for byte.
- `art_problem_keeps_the_picture`, for scene, hero and the backgrounds of tiles.
- `import_needs_confirmation`: nothing is loaded or run before `ConfirmImport`. Two windows: confirming the review that another import has replaced does nothing and says so. The same for `Install`.
- `broken_saved_document_falls_back` to the default preset, and the broken one is kept in a file.
- `widgets_mount_only_when_visible`.
- `act_runs_any_action`: an intent goes to its module, a page or a command becomes a `UiRequest`, an unknown name a quiet notice. A command from a widget carries that widget's grants, one from an imported lobby those of the action; only what the user set here carries none.
- `imported_action_is_limited`: a tile and a reaction of an imported lobby cannot do more than was confirmed. Set anew in the app, they can.
- `sounds_play`: of the skin by name, from a link and from a file. One that is not there yet is silence, and plays the next time.
- `preview_stays_apart`: the builder's preview gets a frame of its own and changes nothing that is saved.
- `saved_widget_updates_every_tile` that shows it, at once.
- `changed_builtin_skin_is_a_copy`; deleting the skin in use goes back to Signal.
- `blob_reads_only_our_files`: a path outside the app's own folders is `NotFound`.

## Build

- A `Skin` sound is a name in `Skin.sfx`: look it up in the skin that is in use, then load it like a file.
- The active document and the frames of built-in widgets are ready before the first slice, so the lobby is right from the first frame.

## Verify

```sh
cargo test -p au-engine --locked --test home
```

## Done when

- Works with fakes.

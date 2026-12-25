+++
id = "ENG-13"
title = "Widget handler"
milestone = "M3"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["ENG-17", "HOM-04", "WGT-03", "AUD-06"]
resources = ["crates/au-engine/src/handlers/widgets/", "crates/au-engine/tests/widgets.rs"]
requirements = ["R-HOM-04", "R-HOM-05", "R-HOM-06", "R-HOM-08"]
+++

# ENG-13 · Widget handler

**Goal:** Widgets, packs and sounds of the lobby run in the engine.

**Read:** [04-engine](../contracts/04-engine.md), [06-home](../contracts/06-home.md), [07-widgets](../contracts/07-widgets.md)

## Interfaces

`WidgetIntent`, `WidgetsSlice`, of `HomeIntent` the packs and `Sound`, the queries `ExportPack`, `WidgetCatalog`, `WidgetManifest`, `Blob`, and `AppData` (WGT-05) on top of `EngineCx`.

## Tests first

- `import_needs_confirmation`: nothing is loaded or run before `ConfirmImport`. Two windows: confirming the review that another import has replaced does nothing and says so. The same for `Install`.
- `widgets_mount_only_when_visible`.
- `imported_action_is_limited`: a tile and a reaction of an imported lobby cannot do more than was confirmed. Set anew in the app, they can.
- `sounds_play`: of the skin by name, from a link and from a file. One that is not there yet is silence, and plays the next time.
- `preview_stays_apart`: the builder's preview gets a frame of its own and changes nothing that is saved.
- `saved_widget_updates_every_tile` that shows it, at once.

## Build

- A `Skin` sound is a name in `Skin.sfx`: look it up in the skin that is in use, then load it like a file.
- The active document and the frames of built-in widgets are ready before the first slice, so the lobby is right from the first frame.

## Verify

```sh
cargo test -p au-engine --locked --test widgets
```

## Done when

- Works with fakes.

+++
id = "ENG-17"
title = "Lobby handler"
milestone = "M3"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["ENG-07", "HOM-01", "HOM-02", "THM-02", "SRC-13"]
resources = ["crates/au-engine/src/handlers/home/", "crates/au-engine/tests/home.rs"]
requirements = ["R-HOM-04", "R-HOM-05"]
+++

# ENG-17 · Lobby handler

**Goal:** The lobby's brain: its document, edits, undo, presets, skins and pictures.

**Read:** [04-engine](../contracts/04-engine.md), [06-home](../contracts/06-home.md)

## Interfaces

`HomeIntent` without `ImportPack`, `ConfirmImport` and `Sound` (ENG-13), `HomeSlice`, the queries `ArtPreview` and `Blob`.

## Tests first

- `edits_are_saved_after_a_pause` of 800 ms, and at once on shutdown.
- `editing_a_builtin_makes_a_copy`, and so does the first change of a newer lobby or one with parts left out. The original JSON stays byte for byte.
- `art_problem_keeps_the_picture`, for scene, hero and the backgrounds of tiles.
- `broken_saved_document_falls_back` to the default preset, and the broken one is kept in a file.
- `act_runs_any_action`: an intent goes to its module, a page or a command becomes a `UiRequest`, an unknown name a quiet notice. A command from a widget carries that widget's grants, one from an imported lobby those of the action; only what the user set here carries none.
- `changed_builtin_skin_is_a_copy`; deleting the skin in use goes back to Signal.
- `blob_reads_only_our_files`: a path outside the app's own folders is `NotFound`.
- `undo_and_redo_after_a_restart`: the history of this run only; the saved lobby is the last one seen.
- `presets`: save as, rename, delete, apply; the one in use cannot vanish.

## Build

- The active document is ready before the first slice, so the lobby is right from the first frame.
- With no preset yet (HOM-03), the default is an empty lobby with the skin Signal and the backup art.

## Verify

```sh
cargo test -p au-engine --locked --test home
```

## Done when

- Works with fakes.

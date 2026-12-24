+++
id = "HOM-04"
title = "Theme packs"
milestone = "M3"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["HOM-02", "THM-02", "WGT-01"]
resources = ["crates/au-home/src/pack/", "crates/au-home/tests/pack.rs"]
requirements = ["R-HOM-05"]
+++

# HOM-04 · Theme packs

**Goal:** Share a whole look as one file, without sharing a problem.

**Read:** [06-home](../contracts/06-home.md), [07-widgets](../contracts/07-widgets.md)

## Interfaces

`export(doc, skin_dir, widgets) -> Result<Vec<u8>, CoreError>`, `inspect(bytes) -> Result<PackReview, PackError>`, `unpack(bytes, files: &dyn Files, into: &str, grants: &[Permission], hosts: &[String]) -> BoxFut<Result<ImportedPack, PackError>>`. `PackReview.id` is the SHA-256 of the bytes.

## Tests first

- `export_import_is_equal`.
- `hostile_zips`: `../x`, `C:\x`, absolute paths, symlinks, two files with one name, 10 GB bomb, 100 000 entries. Nothing is written outside; each is a named error.
- `review_lists_hosts_and_permissions`, hosts of pictures, clips and sounds, and every action in tiles, reactions and settings with what it needs.
- `imported_actions_are_marked`: after `unpack` each of them has the confirmed `grants`, also when the pack itself said `null` or more, and an empty list when nothing was confirmed. Export leaves them out.
- `hosts_nobody_allowed_are_gone`: after `unpack` no link to them is left, not in the scene, a reaction, a tile's picture or a sound.
- `own_widgets_and_skin_travel_along`; a tile whose widget is not in the pack is named in `warnings`.
- `cached_art_is_never_packed`: exporting a preset with linked art keeps the link; the user's own local files are packed only after a yes.
- `inspect_touches_nothing`: no file, no network.

## Build

- Unpack to a temporary folder, check, then move in one step.
- A pack skin or widget with the id of a built-in one is refused.

## Verify

```sh
cargo test -p au-home --locked --test pack
```

## Done when

- 500 fuzzed inputs cause no panic and no stray file.

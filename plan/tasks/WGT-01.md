+++
id = "WGT-01"
title = "Widget manifests and installing"
milestone = "M3"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-04"]
resources = [
  "crates/au-widgets/src/manifest/",
  "crates/au-widgets/src/install/",
  "crates/au-widgets/src/builtin/",
  "crates/au-widgets/build.rs",
  "crates/au-widgets/tests/install.rs",
]
requirements = ["R-HOM-06"]
+++

# WGT-01 · Widget manifests and installing

**Goal:** Know exactly what a widget is and wants before anything of it runs.

**Read:** [07-widgets](../contracts/07-widgets.md), [06-home](../contracts/06-home.md)

## Interfaces

- `Manifest::parse(&str) -> Result<Manifest, Vec<Problem>>`. `view`, `views` and `data` stay raw JSON; WGT-06 checks what is in them.
- `Installer::{review(source) -> WidgetReview, install(review_id, grants), update, remove, list, save_own(id, manifest)}`.
- `builtin() -> &'static [Builtin]`: every folder of `assets/widgets/`, packed into the program by `build.rs`. Adding a folder is enough.

## Tests first

- `problems_are_listed_all_at_once`, each with its JSON path.
- `blocks_or_script`: exactly one of `view`, `views` and `main`.
- `emblem_is_checked` like that of a skin.
- `settings_are_checked`: every `FieldKind`, a default that does not fit, two fields with one key.
- `permissions_are_exact`: `net:*`, `net:127.0.0.1`, `net:localhost`, private addresses and ports are refused; so is `net:` for a block widget.
- `ids`: built-in ones have no dot, own ones start with `user.`, and an installed widget may use neither.
- `hostile_archives` as in HOM-04.
- `update_with_more_permissions_waits`.
- `installs_what_was_reviewed`: the address gives something else the second time, and what is installed is still what was shown. An id that is not the last review is refused.
- `remove_deletes_its_data`.
- `id_belongs_to_first_author`: another widget with the same id and a different author is refused.
- `saving_is_all_or_nothing`: a crash while saving an own widget leaves the old version.
- `new_folder_is_a_new_builtin`.

## Build

- Installed to `<data>/widgets/<id>/<version>/`, read-only. "Load unpacked" uses the folder in place, for authors.
- At most 2 MB unpacked, 64 files; pictures PNG, JPEG, WebP only.

## Verify

```sh
cargo test -p au-widgets --locked --test install
```

## Done when

- Nothing in this task runs a script.

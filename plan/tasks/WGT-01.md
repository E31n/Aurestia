+++
id = "WGT-01"
title = "Widget manifests and installing"
milestone = "M3"
size = "M"
role = "primary"
review = "deep"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-widgets/src/manifest/", "crates/au-widgets/src/install/", "crates/au-widgets/tests/install.rs"]
requirements = ["R-HOM-06"]
+++

# WGT-01 · Widget manifests and installing

**Goal:** Know exactly what a widget is and wants before anything of it runs.

**Read:** [07-widgets](../contracts/07-widgets.md), [06-home](../contracts/06-home.md)

## Interfaces

`Manifest::parse(&str) -> Result<Manifest, Vec<ManifestProblem>>`, `Installer::{review(source) -> WidgetReview, install(review, grants), update, remove, list}`.

## Tests first

- `problems_are_listed_all_at_once`.
- `permissions_are_exact`: `net:*`, `net:127.0.0.1`, `net:localhost`, private addresses and ports are refused.
- `hostile_archives` as in HOM-04.
- `update_with_more_permissions_waits`.
- `remove_deletes_its_data`.
- `id_belongs_to_first_author`: another widget with the same id and a different author is refused.

## Build

- Installed to `<data>/widgets/<id>/<version>/`, read-only. "Load unpacked" uses the folder in place, for authors.
- At most 2 MB unpacked, 64 files; assets PNG, JPEG, WebP only.

## Verify

```sh
cargo test -p au-widgets --locked --test install
```

## Done when

- Nothing in this task runs a script.

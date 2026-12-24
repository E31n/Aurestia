+++
id = "WGT-04"
title = "Widget author kit and samples"
milestone = "M3"
size = "S"
role = "secondary"
review = "standard"
gate = "none"
depends = ["WGT-03"]
resources = ["sdk/widgets/", "crates/au-widgets/tests/samples.rs"]
requirements = ["R-HOM-06"]
+++

# WGT-04 · Widget author kit and samples

**Goal:** Make a first widget in ten minutes.

**Read:** [07-widgets](../contracts/07-widgets.md), [lobby](../design/lobby.md)

## Interfaces

- `sdk/widgets/aurestia-widget.d.ts` with every type and doc comments.
- Samples: `next-up`, `focus-timer`, `lyric-poster`.
- `sdk/widgets/README.md`: tutorial, permission list, limits, publishing as a zip.

## Tests first

- `samples_run_in_the_sandbox` and match their golden trees.
- `types_match_the_host`: every function the host offers is in the `.d.ts`, and the other way round.

## Build

- Tutorial uses "Load unpacked" with automatic reload on save.
- Samples show permissions, configuration, press and storage.

## Verify

```sh
cargo test -p au-widgets --locked --test samples
```

## Done when

- Someone else followed the tutorial successfully.

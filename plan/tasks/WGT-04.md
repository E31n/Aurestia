+++
id = "WGT-04"
title = "Widget author kit and samples"
milestone = "M3"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["WGT-03"]
resources = ["sdk/widgets/", "crates/au-widgets/tests/samples.rs"]
requirements = ["R-HOM-06"]
+++

# WGT-04 · Widget author kit and samples

**Goal:** Make a first widget in ten minutes, with or without code.

**Read:** [07-widgets](../contracts/07-widgets.md), [lobby](../design/lobby.md)

## Interfaces

- `sdk/widgets/widget.schema.json` for block widgets, and `aurestia-widget.d.ts` with every type for scripts, both with comments.
- Samples: `playlist-peek` (blocks), `next-up` and `focus-timer` (scripts).
- `sdk/widgets/README.md`: tutorial, app data, actions, permission list, limits, sharing as a zip.

## Tests first

- `samples_match_their_golden_frames`.
- `schema_and_types_match_the_host`: every topic, value, action, block and field is there, and nothing else.

## Build

- The tables in the README are generated from the catalogue, so they cannot get old.
- The tutorial uses "Load unpacked" with automatic reload on save.

## Verify

```sh
cargo test -p au-widgets --locked --test samples
```

## Done when

- Someone else followed the tutorial successfully.

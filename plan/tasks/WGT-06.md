+++
id = "WGT-06"
title = "Block widgets"
milestone = "M3"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-04"]
resources = [
  "crates/au-widgets/src/blocks/",
  "crates/au-widgets/src/frame/",
  "crates/au-widgets/tests/blocks.rs",
  "crates/au-widgets/tests/golden/",
]
requirements = ["R-HOM-06", "R-HOM-10"]
+++

# WGT-06 · Block widgets

**Goal:** A tree of blocks with `{values}` in it becomes a finished frame.

**Read:** [07-widgets](../contracts/07-widgets.md), [06-home](../contracts/06-home.md)

## Interfaces

```rust
pub fn check(manifest: &serde_json::Value) -> Vec<WidgetProblem>;                       // everything wrong in `view`, `views` and `data` at once, each with its JSON path
pub fn uses(manifest: &serde_json::Value) -> BTreeSet<String>;                          // topics and lists it reads, to know when to run it
pub fn evaluate(manifest: &serde_json::Value, values: &Values, size: [f32; 2]) -> (serde_json::Value, Vec<WidgetProblem>);
pub mod frame { pub fn finish(tree: serde_json::Value, limits: &Limits) -> (WidgetFrame, Vec<WidgetProblem>); }      // shared with scripts
```

## Tests first

- `examples_of_the_contract`: the manifest and every row of "Written / Gives" in `07-widgets.md`.
- `types_are_kept`: a lone `{path}` stays a number, list or cover.
- `missing_values_never_fail`; `every_filter` with odd input.
- `conditions`: each comparison, with missing values on either side.
- `each_with_item_index_and_empty`, also nested.
- `versions_by_size` picks the first that fits.
- `problems_name_the_place`: 30 broken manifests, each with the right JSON path and a sentence a person understands.
- `limits_cut_instead_of_failing`.
- `random_manifests_never_panic`: 50 000 cases.

## Build

- Pure functions: no clock, no I/O. `system` and `live.*` values come from outside.
- Parse each string once per widget and keep the result.

## Verify

```sh
cargo test -p au-widgets --locked --test blocks
```

## Done when

- The example widget evaluates in under 50 µs in release.

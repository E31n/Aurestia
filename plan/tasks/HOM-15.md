+++
id = "HOM-15"
title = "Drawing script widgets"
milestone = "M3"
size = "M"
role = "primary"
review = "standard"
gate = "none"
depends = ["HOM-10", "WGT-02"]
resources = [
  "ui/au-ui-home/src/widget_tree/",
  "ui/au-ui-home/i18n/en/widget_tree.ftl",
  "ui/au-ui-home/tests/widget_tree.rs",
  "ui/au-ui-home/tests/shots/widget_tree/",
  "plan/contracts/golden/widget-layout.json",
]
requirements = ["R-HOM-06"]
+++

# HOM-15 · Drawing script widgets

**Goal:** A user's widget sits in the lobby as if it had always been there.

**Read:** [07-widgets](../contracts/07-widgets.md), [06-home](../contracts/06-home.md)

## Interfaces

`ScriptTile` implementing `Tile` for `script:<id>`, and `layout_tree(&Node, size) -> Vec<Placed>`, shared by tests with the Kotlin renderer through golden files.

## Tests first

- `layout_golden`: 25 trees in `plan/contracts/golden/widget-layout.json` place every node within 0.1 units. This task creates the file.
- `press_reaches_the_script` with the right node id.
- `suspended_widget_says_why` and offers restart.
- `last_good_frame_stays` when a render fails.
- `spectrum_node_is_native` and moves without script calls.

## Build

- Simple flow layout only: columns, rows, stack, spacer with grow. No wrapping, no percentages.

## Verify

```sh
cargo test -p au-ui-home --locked --test widget_tree
```

## Done when

- Three made-up widgets look right in the Signal skin. APP-04 checks the samples in all skins.

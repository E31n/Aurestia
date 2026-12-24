+++
id = "HOM-17"
title = "Widget builder"
milestone = "M3"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["HOM-15", "HOM-18"]
resources = [
  "ui/au-ui-home/src/builder/",
  "ui/au-ui-home/i18n/en/builder.ftl",
  "ui/au-ui-home/tests/builder.rs",
  "ui/au-ui-home/tests/shots/builder/",
  "assets/widget-templates/",
]
requirements = ["R-HOM-10", "R-HOM-08"]
+++

# HOM-17 · Widget builder

**Goal:** Anyone can build a widget that shows what they want from the app, without code.

**Read:** [lobby](../design/lobby.md), [07-widgets](../contracts/07-widgets.md), [10-ui](../contracts/10-ui.md), [language](../design/language.md)

## Interfaces

View for `WidgetBuilder`: block tree, live preview, fields of the selected block, "Code" tab. Reached from the shelf, from "Make a copy" on any tile, and from the customise sheet. The route's `text` names the widget to open; without it the templates are shown.

## Tests first

- `tasks_two_to_four_of_DSN_02`, played through by simulated input, end in the expected `widget.json`.
- `every_built_in_widget_round_trips`: open, change nothing, save: the same `widget.json`.
- `preview_follows_every_change` within 100 ms, with the user's own data (`WidgetIntent::Preview`).
- `data_picker`: search, current value next to each entry, lists offer "repeat for each"; the result is right without knowing the notation.
- `drag_blocks` in the tree and in the preview; `undo_redo`; `copy_paste_blocks`.
- `make_it_a_setting` turns a fixed value into a setting of the widget.
- `versions_by_size` with the size slider.
- `emblem_editor`: take one of the built-in emblems or build one from ready shapes, with colour token and motion per layer.
- `problem_is_shown_at_its_block`; a broken widget can still be saved as a draft.
- `code_tab_and_tree_stay_in_step`, also with invalid JSON.
- `keyboard_only`.

## Build

- The builder edits the manifest and nothing else. What it cannot show in the tree it keeps untouched.
- Nine templates in `assets/widget-templates/`, one of them for lyrics: no built-in widget shows them (ADR-26).
- Take over what DSN-02 taught (`mockup/builder/NOTES.md`).

## Verify

```sh
cargo test -p au-ui-home --locked --test builder
```

## Done when

- Someone who has never seen it did the four tasks of DSN-02 without help.

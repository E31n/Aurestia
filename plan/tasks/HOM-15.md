+++
id = "HOM-15"
title = "Block renderer"
milestone = "M3"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["HOM-10", "UIX-02", "UIX-23", "UIX-07"]
resources = [
  "ui/au-ui-home/src/blocks/",
  "ui/au-ui-home/i18n/en/blocks.ftl",
  "ui/au-ui-home/tests/blocks.rs",
  "ui/au-ui-home/tests/shots/blocks/",
]
requirements = ["R-HOM-06", "R-HOM-08"]
+++

# HOM-15 · Block renderer

**Goal:** Any frame, from any widget, looks and behaves like a part of the app.

**Read:** [07-widgets](../contracts/07-widgets.md), [06-home](../contracts/06-home.md), [10-ui](../contracts/10-ui.md), [language](../design/language.md)

## Interfaces

`blocks::draw(frame: &WidgetFrame, area: Size, cx: &mut BlockCx) -> AnyElement`.

## Tests first

- `every_block_every_field`: a picture for each block, and for each field that changes it.
- `live_values_move_between_frames`: a progress bar runs smoothly with one frame per song.
- `sliders_and_toggles_send_the_right_intents` and follow the slices.
- `press_and_hold_send_their_ids`; the inner block wins.
- `scroll_and_carousel` with wheel, touch and keyboard; both stop under the pointer.
- `long_text_is_cut_with_an_ellipsis`; `right_to_left_text`.
- `unknown_block_is_empty_space`.
- `accessibility_tree` has a label for everything that can be pressed.
- `only_changed_blocks_are_built_again`, and a new frame of one tile leaves the others alone.

## Build

- One small file per block. Use what `au-ui-kit` has: controls, covers, `spectrum`, `sung_line`. Draw nothing twice.
- Lengths are lobby units, inside a tile at least 8 px; text sizes as in the [contract](../contracts/07-widgets.md#blocks).
- `emblem`: each layer is rasterised once per skin, widget and size, and then only turned, shifted and scaled by the graphics card.
- `picture`, `cover`: decoding never blocks a frame.

## Verify

```sh
cargo test -p au-ui-home --locked --test blocks
```

## Done when

- A frame with 100 blocks builds in under 1 ms in release.

+++
id = "HOM-18"
title = "Changing a tile from the inside"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["HOM-14"]
resources = [
  "ui/au-ui-home/src/tile_settings/",
  "ui/au-ui-home/src/pickers/",
  "ui/au-ui-home/i18n/en/tile_settings.ftl",
  "ui/au-ui-home/tests/tile_settings.rs",
  "ui/au-ui-home/tests/shots/tile_settings/",
]
requirements = ["R-HOM-09", "R-HOM-08"]
+++

# HOM-18 · Changing a tile from the inside

**Goal:** Touch a word on a tile and make it say something else.

**Read:** [lobby](../design/lobby.md#changing-it-by-hand), [07-widgets](../contracts/07-widgets.md), [06-home](../contracts/06-home.md), [10-ui](../contracts/10-ui.md)

## Interfaces

What a loose, selected tile offers on itself: chips at its parts, the folded corner, the swatch, the four gestures. And the pickers the builder uses as well: data, action, playlist, album, artist, page, icon, colour, font, picture. No panel (ADR-66).

## Tests first

- `parts_offer_alternatives`: a press on a number, word, cover or button of a loose tile shows chips with real values around it; choosing one changes the tile's `config` at once.
- `every_setting_is_reachable`: each `FieldKind` of a widget has its place on the tile. What belongs to no part sits at the folded corner.
- `fold_turns_to_the_next_content`, also with `F`.
- `swatch_and_ground`: colours of the cover, of the theme, a pipette for the scene; glass, solid, cover, none; "as the skin says" is always one of them.
- `gestures`: tap, double tap, long press and wheel around the tile, each opens the palette with every action of the catalogue and every command; "Try it" runs it.
- `use_look_for_all` and `copy_look` in the tile's own menu (right click).
- `contrast_warning` for unreadable colours, without forbidding them.
- `make_a_copy` opens the widget in the builder.
- `keyboard_only`, and everything undoable.

## Build

- The catalogue comes from `Query::WidgetCatalog`; commands from `Registry::get(cx)`.

## Verify

```sh
cargo test -p au-ui-home --locked --test tile_settings
```

## Done when

- Works with `FakeEngine`.

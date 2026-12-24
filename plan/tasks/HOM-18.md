+++
id = "HOM-18"
title = "Tile settings: content, look, actions"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["HOM-14", "DSN-02"]
resources = [
  "ui/au-ui-home/src/tile_settings/",
  "ui/au-ui-home/src/pickers/",
  "ui/au-ui-home/i18n/en/tile_settings.ftl",
  "ui/au-ui-home/tests/tile_settings.rs",
  "ui/au-ui-home/tests/shots/tile_settings/",
]
requirements = ["R-HOM-09", "R-HOM-08"]
+++

# HOM-18 · Tile settings: content, look, actions

**Goal:** Click a tile and make it yours.

**Read:** [lobby](../design/lobby.md), [07-widgets](../contracts/07-widgets.md), [06-home](../contracts/06-home.md), [10-ui](../contracts/10-ui.md)

## Interfaces

`tile_settings::panel` with the tabs Content, Look, Actions, and the pickers the builder uses as well: data, action, playlist, album, artist, page, icon, colour, font, picture.

## Tests first

- `task_one_of_DSN_02`, played through by simulated input, gives the expected tile.
- `form_from_settings`: every `FieldKind` gets the right control, and the change shows on the tile at once.
- `every_look_field` can be set and put back to "as the skin says".
- `action_picker_lists_everything`: all actions of the catalogue and all commands of the registry, searchable, with their options; "Try it" runs the action.
- `use_look_for_all` and `copy_look`.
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

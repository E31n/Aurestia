+++
id = "HOM-16"
title = "Customise sheet"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["HOM-03", "HOM-11", "HOM-18", "HOM-19"]
resources = [
  "ui/au-ui-home/src/customise/",
  "ui/au-ui-home/i18n/en/customise.ftl",
  "ui/au-ui-home/tests/customise.rs",
  "ui/au-ui-home/tests/shots/customise/",
]
requirements = ["R-HOM-02", "R-HOM-03", "R-HOM-05"]
+++

# HOM-16 · Customise sheet

**Goal:** Change everything about the lobby in one friendly place, and see it at once.

**Read:** [lobby](../design/lobby.md), [06-home](../contracts/06-home.md), [07-widgets](../contracts/07-widgets.md)

## Interfaces

View for `Customise` with Scene, Hero, Skin, Tiles, Widgets, Presets, and a settings page "Lobby and widgets" that opens it. `Query::ArtPreview` answers the link check, `Query::ExportPack` gives the file to save.

## Tests first

- `paste_link_flow`: paste, checking, preview, position, done. Each `ArtProblem` has its own text.
- `paste_works_anywhere_on_the_sheet` with `Ctrl+V`, and by dropping a file or link.
- `position_by_dragging` changes focal point and zoom live.
- `skin_cards_are_live`, and `adjust_makes_an_own_skin`: fonts, corners, borders, shadow, colours; the built-in one stays as it was.
- `reactions`: add one, choose the trigger, draw the spot on the picture, pick a clip by link or file, gesture, text, sound and action, try it, undo, delete.
- `credit_link_opens_the_page`.
- `presets`: save, rename, duplicate, delete, export, import, reset.
- `pack_import_review`: shows hosts, permissions and what a touch does; nothing is applied before "Add".
- `widget_permissions` can be changed later.
- `zerochan_name_hint` appears the first time a Zerochan link is used, and explains why.

## Build

- Skin cards draw the real skin with the user's own current song. Pickers for fonts, colours and pictures are those of HOM-18.
- Everything goes through undo.

## Verify

```sh
cargo test -p au-ui-home --locked --test customise
```

## Done when

- Works with `FakeEngine`.

+++
id = "HOM-16"
title = "Customise sheet"
milestone = "M3"
size = "M"
role = "primary"
review = "standard"
gate = "none"
depends = ["HOM-11", "HOM-14"]
resources = [
  "ui/au-ui-home/src/customise/",
  "ui/au-ui-home/i18n/en/customise.ftl",
  "ui/au-ui-home/tests/customise.rs",
  "ui/au-ui-home/tests/shots/customise/",
]
requirements = ["R-HOM-02", "R-HOM-03", "R-HOM-05", "R-HOM-06"]
+++

# HOM-16 · Customise sheet

**Goal:** Change everything about the lobby in one friendly place, and see it at once.

**Read:** [lobby](../design/lobby.md), [06-home](../contracts/06-home.md), [07-widgets](../contracts/07-widgets.md)

## Interfaces

View for `Customise` with Scene, Hero, Skin, Layout, Widgets, Presets, and a settings page "Lobby and widgets" that opens it. `Query::ArtPreview` answers the link check, `Query::ExportPack` gives the file to save.

## Tests first

- `paste_link_flow`: paste, checking, preview, position, done. Each `ArtProblem` has its own text.
- `paste_works_anywhere_on_the_sheet` with `Ctrl+V`, and by dropping a file or link.
- `presets`: save, rename, duplicate, delete, export, import.
- `position_by_dragging` changes focal point and zoom live.
- `credit_link_opens_the_page`.
- `pack_import_review`: shows hosts and permissions; nothing is applied before "Add".
- `widget_permissions` can be changed later.
- `zerochan_name_hint` appears the first time a Zerochan link is used, and explains why.

## Build

- Skin cards draw the real skin with the user's own current song.
- Everything goes through undo.

## Verify

```sh
cargo test -p au-ui-home --locked --test customise
```

## Done when

- Works with `FakeEngine`.

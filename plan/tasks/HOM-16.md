+++
id = "HOM-16"
title = "Scene, character and all lobbies"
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

# HOM-16 · Scene, character and all lobbies

**Goal:** Drop a picture and it is there. Zoom out and see every lobby alive.

**Read:** [lobby](../design/lobby.md#changing-it-by-hand), [06-home](../contracts/06-home.md), [07-widgets](../contracts/07-widgets.md)

## Interfaces

The view for `Customise` is "All lobbies". On the loose lobby itself: dropping, dragging and scaling the art, and reactions on the character. The settings page "Lobby" holds motion, sounds and widget permissions. `Query::ArtPreview` answers the link check, `Query::ExportPack` gives the file to save.

## Tests first

- `drop_or_paste_anywhere`: picture, link, file. A transparent picture becomes the character, any other the scene; a chip offers the other choice. Each `ArtProblem` has its own text.
- `position_by_dragging` changes focal point and zoom live; up and down on the sky changes how dark the scene is.
- `reactions`: hold a spot, write what it says or choose what it does, pull the spot larger, try it, undo, delete.
- `all_lobbies`: side by side and alive; open, new, duplicate, rename in place, delete with undo, share.
- `skins_on_my_own_lobby`, and an own copy when one is changed; the built-in one stays as it was.
- `pack_import_review`: shows hosts, permissions and what a touch does; nothing is applied before "Add".
- `widget_permissions` can be changed later.
- `credit_link_opens_the_page`, and `zerochan_name_hint` appears the first time a Zerochan link is used.

## Build

- No sheet and no tabs (ADR-66). Pickers for fonts, colours and pictures are those of HOM-18.
- Everything goes through undo.

## Verify

```sh
cargo test -p au-ui-home --locked --test customise
```

## Done when

- Works with `FakeEngine`.

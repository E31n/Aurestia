+++
id = "THM-03"
title = "Six more skins"
milestone = "M3"
size = "L"
role = "developer"
review = "standard"
gate = "none"
depends = ["THM-02", "HOM-12"]
resources = [
  "assets/skins/afterglow/",
  "assets/skins/glacier/",
  "assets/skins/vinyl/",
  "assets/skins/lantern/",
  "assets/skins/arcade/",
  "assets/skins/blueprint/",
  "ui/au-ui-home/tests/skins.rs",
  "ui/au-ui-home/tests/shots/skins/",
  "plan/design/lobby.md",
]
requirements = ["R-HOM-02"]
+++

# THM-03 · Six more skins

**Goal:** Seven skins that feel like seven different places.

**Read:** [lobby](../design/lobby.md), [06-home](../contracts/06-home.md), [language](../design/language.md)

## Tests first

- `all_load_and_pass_contrast`, with own looks for at least `tile`, `hero`, `accent`, `bubble` and `chip`.
- `all_have_licences`: every font and texture has a licence file and a line in `SOURCES.md`.
- Pictures of the default lobby in every skin, landscape and portrait.

## Build

- Follow the skin table in `lobby.md`. Change material, type, icons, badges, gauges and press feedback, not only colour.
- Icons: original SVGs in one style per skin, 24 icons each. Never trace game icons.
- Emblems of its own for at least the eight widgets of HOM-12, and ornament that fits the material.
- Check fonts are OFL or similar before using them; replace any that are not.

## Verify

```sh
cargo test -p au-ui-home --locked --test skins
```

## Done when

- The owner has seen the pictures. Their notes are in the skins or in `lobby.md`.

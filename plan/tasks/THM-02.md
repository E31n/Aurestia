+++
id = "THM-02"
title = "Skin format and the Signal skin"
milestone = "M3"
size = "M"
role = "primary"
review = "standard"
gate = "none"
depends = ["THM-01"]
resources = ["crates/au-theme/src/skin/", "crates/au-theme/tests/skin.rs", "assets/skins/signal/"]
requirements = ["R-HOM-02"]
+++

# THM-02 · Skin format and the Signal skin

**Goal:** A folder with one JSON file changes the look of the whole lobby.

**Read:** [06-home](../contracts/06-home.md), [lobby](../design/lobby.md), [language](../design/language.md)

## Interfaces

`Skin::load(dir) -> Result<Skin, Vec<SkinProblem>>`, `ResolvedSkin::new(&Skin, &ThemeTokens)` with every colour ready to draw, `builtin_skins()`, and `assets/skins/signal/skin.schema.json` for authors.

## Tests first

- `signal_loads_and_passes_contrast`.
- `problems_are_listed_all_at_once` with the JSON path of each.
- `unreadable_skin_is_refused`: ink on fill under 4.5:1.
- `accent_follows_cover_and_stays_readable` for 500 random accents.
- `missing_font_uses_ui_face`.
- `nothing_outside_the_folder`: `../` and absolute paths fail.

## Build

- Signal: white card, black condensed type, one hot bar on the top edge that sticks out a little, dotted texture fading in one corner, watermark icons at 8 %.
- Fonts as `.ttf` with their licence file next to them.

## Verify

```sh
cargo test -p au-theme --locked --test skin
```

## Done when

- A new skin needs no code.

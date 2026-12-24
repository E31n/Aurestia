+++
id = "THM-02"
title = "Skin format and the default skin"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["THM-01"]
resources = ["crates/au-theme/src/skin/", "crates/au-theme/tests/skin.rs", "assets/skins/signal/", "crates/au-theme/build.rs"]
requirements = ["R-HOM-02", "R-HOM-12"]
+++

# THM-02 · Skin format and the default skin

**Goal:** A folder with one JSON file changes the look of the whole lobby.

**Read:** [06-home](../contracts/06-home.md), [lobby](../design/lobby.md), [language](../design/language.md)

## Interfaces

- `Skin::load(dir) -> Result<Skin, Vec<SkinProblem>>` and `Skin::save(dir)`.
- `ResolvedSkin::new(&Skin, &ThemeTokens)` with every colour ready to draw. `ResolvedSkin::tile(&TileStyle) -> DrawnTile`: the skin's look plus the tile's own changes. GPUI and Compose both draw exactly that.
- `builtin_skins()`: every folder of `assets/skins/`, packed into the program by `build.rs`.
- `assets/skins/signal/skin.schema.json` for authors.

## Tests first

- `signal_loads_and_passes_contrast`.
- `tile_style_overrides_the_skin`: each field alone, and nothing else changes; an empty style changes nothing.
- `missing_variant_looks_like_tile`.
- `own_tile_colours_only_warn` when they are hard to read.
- `problems_are_listed_all_at_once` with the JSON path of each.
- `unreadable_skin_is_refused`: ink on fill under 4.5:1.
- `accent_follows_cover_and_stays_readable` for 500 random accents.
- `missing_font_uses_ui_face`.
- `emblem_and_ornament_limits`: 12 layers per emblem, 8 ornaments with 24 layers per variant, path data up to 4 KB with only path commands, `beats` 0.25 to 64, up to 8 dashes above 0; what is over or broken is named and left out.
- `skin_emblem_beats_the_widgets_own`, and both take the skin's colours.
- `nothing_outside_the_folder`: `../` and absolute paths fail.

## Build

- The default skin is the look the owner chose in DSN-01, with an emblem for every built-in widget. Its folder is `assets/skins/signal/` unless DSN-01 names another one.
- Fonts as `.ttf` with their licence file next to them.

## Verify

```sh
cargo test -p au-theme --locked --test skin
```

## Done when

- A new skin needs no code.

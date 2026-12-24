+++
id = "THM-01"
title = "Colours from covers"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-theme/src/palette/", "crates/au-theme/src/tokens/", "crates/au-theme/tests/tokens.rs"]
requirements = ["R-UI-01"]
+++

# THM-01 · Colours from covers

**Goal:** Every album gives a beautiful, readable theme in light, dark and true black.

**Read:** [10-ui](../contracts/10-ui.md), [language](../design/language.md), [06-home](../contracts/06-home.md)

## Interfaces

```rust
pub fn palette(rgba: &[u8], w: u32, h: u32) -> Palette;                 // Palette { seed: Rgb, swatches: Vec<Rgb> }
pub fn tokens(seed: Rgb, mode: ResolvedMode, contrast: u8) -> ThemeTokens;    // ResolvedMode { Light, Dark, Amoled }
pub fn contrast_ratio(a: Rgb, b: Rgb) -> f32;  pub fn ensure_contrast(fg: Rgb, bg: Rgb, min: f32) -> Rgb;
```

## Tests first

- `always_readable`: for 5 000 random seeds in all modes, `ink`, `inkMuted` and `accentInk` have at least 4.5:1 on their surfaces, `focus` 3:1.
- `amoled_is_black`: `background` is `#000000`.
- `grey_cover_gets_neutral_theme`: a black-and-white cover does not become pink.
- `same_cover_same_theme`, also after rescaling the image.
- `is_fast`: 512 × 512 in under 15 ms in release.

## Build

- `material-colors` for quantising and tones. Score swatches by chroma and share; ignore near-white and near-black borders.
- `contrast` 0 to 100 moves inks towards the extreme.
- The seed used when nothing plays is `#E9B44C`.

## Verify

```sh
cargo test -p au-theme --locked --test tokens
```

## Done when

- A contact sheet of 24 generated covers with their themes is saved to `target/themes.png` for the reviewer.

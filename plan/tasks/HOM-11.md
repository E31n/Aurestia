+++
id = "HOM-11"
title = "Scene, hero and effects"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["HOM-10", "HOM-03"]
resources = [
  "ui/au-ui-home/src/scene/",
  "ui/au-ui-home/i18n/en/scene.ftl",
  "ui/au-ui-home/tests/scene.rs",
  "ui/au-ui-home/tests/shots/scene/",
]
requirements = ["R-HOM-02", "R-HOM-03", "R-HOM-07", "R-UI-04"]
+++

# HOM-11 · Scene, hero and effects

**Goal:** The background and the character feel deep, and are never missing.

**Read:** [06-home](../contracts/06-home.md), [lobby](../design/lobby.md), [language](../design/language.md)

## Interfaces

`scene::layer` drawing scene, effects and hero behind the tiles; `blurred_scene()` for frosted tiles.

## Tests first

- `never_blank`: with loading, failed and offline `ArtState`, something is always drawn.
- `swap_is_a_crossfade` of 240 ms, without a flash.
- `cover_fit_and_focal_point` at five aspect ratios: the focal point stays visible.
- `parallax_order`: scene moves least, hero more, tiles not at all; the edges of the picture never show.
- `effects_stop_when_hidden_or_paused`.
- `animated_art_plays_its_frames` and stops with reduced motion.

## Build

- Effects are at most 120 small sprites, drawn with stock primitives.
- "Breathe" scales the hero by 0.6 % over 5 s from its feet.
- Scene follows the album cover when `ArtRef::Cover`: blurred and tinted.

## Verify

```sh
cargo test -p au-ui-home --locked --test scene
```

## Done when

- Works with `FakeEngine` and the built-in art.

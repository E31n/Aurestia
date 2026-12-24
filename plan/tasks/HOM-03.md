+++
id = "HOM-03"
title = "Built-in presets and fallback art"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "owner"
depends = ["HOM-01", "HOM-02", "DSN-01"]
resources = ["crates/au-home/src/presets/", "crates/au-home/tests/presets.rs", "assets/presets/", "assets/art/"]
requirements = ["R-HOM-03", "R-HOM-05", "R-HOM-01"]
+++

# HOM-03 · Built-in presets and fallback art

**Goal:** The first look at Aurestia is already beautiful, online or offline.

**Read:** [lobby](../design/lobby.md), [06-home](../contracts/06-home.md), [language](../design/language.md)

## Interfaces

`builtin_presets() -> Vec<HomeDoc>` and `builtin_art(id) -> ArtAsset`: the scene `dawn-relay` and the character `muse-01` from the mockup of DSN-01, nothing else (ADR-34).

## Tests first

- `presets_are_valid_without_fixes`, in both orientations.
- `every_link_has_fallback_and_page`.
- `art_is_licensed`: each file has an entry in `assets/art/SOURCES.md` with author and licence.
- `art_is_small`: both pictures together under 1 MB.

## Build

- Seven presets, one per skin. `signal-lobby` equals the golden file except for its art links.
- They differ in layout and in what their tiles show and do, not only in colour. Together they use every built-in widget of HOM-12 and HOM-13 except `greeting`, so people see what is possible. None shows lyrics (ADR-26).
- Links to official or fan art as the owner wants (`lobby.md`, Default art). A person checks each link: right character, safe for work, right page.
- Links live only in `assets/presets/*.json`, so they can be swapped without touching code.
- Draw no new art. The owner replaces the backup later: two files in `assets/art/`, no code.
- At least two presets show living art with reactions that work with the backup character: a hop and a line of text when touched, notes when a song is liked.

## Verify

```sh
cargo test -p au-home --locked --test presets
```

## Done when

- The owner approved the presets and the links.

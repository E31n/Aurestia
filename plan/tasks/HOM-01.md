+++
id = "HOM-01"
title = "Lobby layout"
milestone = "M3"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = [
  "crates/au-home/src/layout/",
  "crates/au-home/tests/layout.rs",
  "plan/tools/lobby.py",
  "plan/contracts/golden/layout.json",
  "plan/design/lobby-landscape.svg",
  "plan/design/lobby-portrait.svg",
]
requirements = ["R-HOM-01"]
+++

# HOM-01 · Lobby layout

**Goal:** Tiles are in the right place in every window.

**Read:** [06-home](../contracts/06-home.md)

## Interfaces

```rust
pub fn orientation(w: f32, h: f32) -> LayoutKind;
pub fn solve(layout: &Layout, kind: LayoutKind, w: f32, h: f32) -> Solved;       // Solved { unit: f32, tiles: Vec<Placed { id, x, y, w, h, block: u16 }> }
pub fn to_canvas(solved: &Solved, block: u16, x: f32, y: f32) -> [f32; 2];       // window px back to units, for dragging
```

## Tests first

- `matches_golden`: every rectangle in `plan/contracts/golden/layout.json` within 0.01 px.
- `always_inside`: for random layouts inside the canvas and windows from 320 × 568 to 5120 × 1440, every tile is completely visible.
- `blocks_keep_their_distances` in every window.
- `own_pin_leaves_the_block`; `stretch_grows`.
- `to_canvas_inverts_solve`.
- `resizing_is_steady`: changing the window by 1 px moves no tile by more than 2 px, except where the orientation changes.

## Build

- Port the solver from `plan/tools/lobby.py`. `f64` inside, `f32` outside.

## Verify

```sh
cargo test -p au-home --locked --test layout
python plan/tools/lobby.py check
```

## Done when

- If a test shows the reference is wrong, fix `lobby.py`, regenerate the golden file and wireframes, and say so.

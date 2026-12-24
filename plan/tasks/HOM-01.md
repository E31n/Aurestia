+++
id = "HOM-01"
title = "Lobby geometry"
milestone = "M3"
size = "S"
role = "primary"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = [
  "crates/au-home/src/project/",
  "crates/au-home/src/solver/",
  "crates/au-home/tests/geometry.rs",
  "plan/tools/lobby.py",
  "plan/contracts/golden/projection.json",
  "plan/design/lobby-landscape.svg",
  "plan/design/lobby-portrait.svg",
]
requirements = ["R-HOM-01", "R-HOM-07"]
+++

# HOM-01 · Lobby geometry

**Goal:** The one place that knows where every panel corner is.

**Read:** [06-home](../contracts/06-home.md)

## Interfaces

```rust
pub struct Camera;  impl Camera { pub fn new(w: f32, h: f32, stage: &Stage, pose: Pose) -> Self; pub fn project(&self, g: &SolvedGroup, u: f32, v: f32) -> Point; pub fn unproject(&self, g: &SolvedGroup, p: Point) -> (f32, f32); }
pub struct Pose { pub x: f32, pub y: f32 }                         // -1..=1 from pointer or gyro
pub fn solve(layout: &Layout, stage: &Stage, w: f32, h: f32) -> Vec<SolvedGroup>;   // pivot, scale, top
pub fn hit(groups: &[SolvedGroup], cam: &Camera, p: Point) -> Option<(&str, [f32; 2])>;
```

## Tests first

- `matches_golden`: every corner in `plan/contracts/golden/projection.json` within 0.05 px.
- `unproject_inverts_project` for random groups and points.
- `pose_never_moves_the_layout`: `solve` does not take a pose.
- `every_viewport_is_usable`: from 320 × 568 to 5120 × 1440, each panel is at least 44 px high and at least 90 % visible, except where the document asks for bleed.
- `hit_prefers_the_top_panel`.

## Build

- Port `plan/tools/lobby.py` line by line. `f64` inside, `f32` outside.

## Verify

```sh
cargo test -p au-home --locked --test geometry
python plan/tools/lobby.py check
```

## Done when

- If a test shows the reference is wrong, fix `lobby.py`, regenerate the golden file and wireframes, and say so.

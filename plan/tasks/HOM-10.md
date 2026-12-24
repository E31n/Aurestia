+++
id = "HOM-10"
title = "Stage renderer"
milestone = "M3"
size = "L"
role = "primary"
review = "deep"
gate = "none"
depends = ["HOM-01", "UIX-01", "SPK-01", "DSN-01", "THM-02"]
resources = ["ui/au-ui-home/"]
requirements = ["R-HOM-01", "R-HOM-07"]
+++

# HOM-10 · Stage renderer

**Goal:** Draw tilted panels with sharp text and pictures, and let tiles draw on them without knowing about tilt.

**Read:** [06-home](../contracts/06-home.md), [lobby](../design/lobby.md), [10-ui](../contracts/10-ui.md), [language](../design/language.md)

## Interfaces

View for `Home`. From back to front it stacks `scene::layer`, the stage, `editor::overlay` and `customise::sheet`; all but the stage are stubs here. `tiles::core`, `tiles::live`, `tiles::ambient` and `widget_tree` each have a `register(&mut TileRegistry)` stub the stage already calls. Later tasks fill only their own folder.

```rust
pub trait Tile { fn id(&self) -> &'static str; fn draw(&self, cx: &mut TileCx); fn press(&self, at: [f32; 2], cx: &TileCx) -> Option<PanelAction>; fn frames(&self) -> FrameNeed; fn label(&self, cx: &TileCx) -> SharedString; }
pub enum FrameNeed { OnChange, EverySecond, WhilePlaying }
impl TileCx { pub fn size(&self) -> [f32; 2]; pub fn slices(&self) -> &Slices; pub fn skin(&self) -> &ResolvedSkin; pub fn config<T>(&self) -> T;
    pub fn text(&mut self, at: [f32; 2], value: &str, role: TextRole, style: TextStyle) -> [f32; 2]; pub fn cover(&mut self, rect: [f32; 4], id: Option<CoverId>, round: f32); pub fn icon(&mut self, at: [f32; 2], name: &str, size: f32, ink: Ink);
    pub fn rect(&mut self, rect: [f32; 4], fill: Ink, round: f32); pub fn bar(&mut self, rect: [f32; 4], value: f32); pub fn ring(&mut self, center: [f32; 2], r: f32, value: f32); pub fn path(&mut self, points: &[[f32; 2]], fill: Ink); }
pub fn register_tile(tiles: &mut TileRegistry, make: fn(&Panel) -> Box<dyn Tile>);
```
All positions are lobby units inside the panel.

## Tests first

- `corners_match_solver` within 0.5 px in a headless picture.
- `press_hits_the_right_tile` through the inverse projection, also while the pointer moves the camera.
- `keyboard_walks_panels` in reading order, with a projected focus ring; the accessibility tree has every tile's label.
- `unknown_tile_is_a_friendly_panel`, and `tile_without_a_page_is_left_out` of the shelf when its route is not registered.
- `idle_costs_nothing`: paused music and a still pointer request no frames.
- `reduced_motion_is_still`.
- Pictures of the default lobby at 1920 × 1080, 2560 × 1080, 1280 × 960, 412 × 915.

## Build

- Start from the SPK-01 code and its measured choices (strip width, caches).
- Draws the panel body from the skin: fill, texture, border, accent bar, badge, watermark. Tiles draw only content.
- Entrance and beat pulse as in `language.md`.
- Flat groups (`yaw 0`) use normal elements.

## Verify

```sh
cargo test -p au-ui-home --locked --test stage
cargo run -p au-ui-home --release --example stage
```

## Done when

- The frame budget in `quality.md` holds with 14 tiles moving; numbers are in the summary.

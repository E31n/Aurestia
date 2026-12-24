+++
id = "HOM-10"
title = "Stage and tiles"
milestone = "M3"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["HOM-01", "UIX-01", "DSN-01", "THM-02"]
resources = ["ui/au-ui-home/"]
requirements = ["R-HOM-01", "R-HOM-07", "R-HOM-09"]
+++

# HOM-10 · Stage and tiles

**Goal:** The lobby on screen: scene behind, tiles in their skin in front, everything reachable by mouse, touch and keyboard.

**Read:** [06-home](../contracts/06-home.md), [lobby](../design/lobby.md), [10-ui](../contracts/10-ui.md), [language](../design/language.md)

## Interfaces

View for `Home`. From back to front it stacks `scene::layer`, the tiles, `editor::overlay`, `tile_settings::panel` and `customise::sheet`. Inside a tile it calls `blocks::draw(frame, area, cx)`. All but the tiles are stubs here; later tasks fill only their own folder.

`TileBody`: draws one tile as `ResolvedSkin::tile` says (skin plus the tile's own style), and turns tap, double tap, hold and scroll into `HomeIntent::Act`. The command `home.hideTiles` hides all tiles; any tap brings them back.

## Tests first

- `rects_match_layout` in a headless picture, at five window sizes.
- `every_style_field_changes_the_picture`, and "as the skin says" changes nothing.
- `actions_reach_the_app`: tap, double, hold and scroll each send the action from the document; a press on a block inside wins over the tile.
- `keyboard_walks_tiles` in reading order; Enter taps, `Shift`+Enter holds. Every tile has a role and a label.
- `missing_widget_is_a_quiet_tile`.
- `hidden_tiles_come_back` with a tap, a key press, or after leaving the page.
- `ornaments_and_emblems_move` on the graphics card alone: a turning layer builds no element again. Ornament catches no press and is hidden from screen readers.
- `quiet_when_nobody_looks`: a hidden or minimised window requests no frames, `Motion.idle` 0 and paused music neither. Paused with idle motion: 30 frames per second at most.
- `units_inside_a_tile`: in small windows the widget is mounted with the size that fits 8 px units, and press areas grow to 44 px on touch where there is room; between two small neighbours the nearer one gets it.
- `reduced_motion_is_still`.
- Pictures of the default lobby at 1920 × 1080, 2560 × 1080, 1280 × 960, 412 × 915.

## Build

- Ordinary GPUI elements, placed absolutely. Lobby units become pixels in one place.
- Mounts a widget for each visible tile (`WidgetIntent::Mount`), watches its own `EngineApi::frame`, and unmounts it when the lobby is left. A new frame draws one tile again, not the lobby. Coming back shows the last frames at once.
- Frosted tiles as described in `06-home.md`.
- Entrance and beat pulse as in `language.md`.

## Verify

```sh
cargo test -p au-ui-home --locked --test stage
cargo run -p au-ui-home --release --example stage
```

## Done when

- The lobby budget in `quality.md` holds with 20 tiles; numbers are in the summary.

+++
id = "HOM-13"
title = "Built-in widgets: live and small ones"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["HOM-15", "WGT-05", "WGT-06"]
resources = [
  "assets/widgets/greeting/",
  "assets/widgets/news/",
  "assets/widgets/ring/",
  "assets/widgets/stats/",
  "assets/widgets/bookmarks/",
  "assets/widgets/clock/",
  "assets/widgets/visualizer/",
  "assets/widgets/picture/",
  "assets/widgets/shortcut/",
  "assets/widgets/hud-actions/",
  "assets/widgets/hud-status/",
  "crates/au-widgets/tests/builtin_live.rs",
  "ui/au-ui-home/tests/builtin_live.rs",
  "ui/au-ui-home/tests/shots/builtin_live/",
]
requirements = ["R-HOM-01", "R-HOM-08", "R-HOM-10"]
+++

# HOM-13 · Built-in widgets: live and small ones

**Goal:** The parts that make the lobby feel alive: news, ring, chips, clock, visualiser, shortcuts, greeting, status.

**Read:** [lobby](../design/lobby.md), [07-widgets](../contracts/07-widgets.md), [06-home](../contracts/06-home.md)

## Interfaces

The widgets of the table in `lobby.md` that name HOM-13.

## Tests first

- `greeting_fits_the_time_of_day`, or shows the user's own line.
- `news_rotates_every_8_s`, stops under the pointer, and shows its position.
- `ring_modes`: song progress, minutes today against a goal, day streak.
- `shortcut_runs_any_action`, for example "sleep in 30 minutes" or "open statistics".
- `hud_battery_only_on_battery_devices`.
- `eye_button_hides_the_tiles` through `home.hideTiles` (HOM-10).
- One picture per widget at its smallest, default and largest size, and on a phone of 360 × 640, where the small tiles are 7.5 units high: at least two lines or a number with its label, nothing cut. At 640 × 360 `hud-actions` is 168 px wide: it shows as many buttons as fit with 44 px each, the others behind "More".
- `every_widget_has_an_emblem`; the chips have a small one.

## Build

- Blocks only. The greeting uses `enter: type`, which is instant with reduced motion.

## Verify

```sh
cargo test -p au-widgets --locked --test builtin_live
cargo test -p au-ui-home --locked --test builtin_live
```

## Done when

- `check` (WGT-06) finds no problem in any of them, so the builder can open them all.

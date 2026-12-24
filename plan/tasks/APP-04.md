+++
id = "APP-04"
title = "Lobby release for desktop and web"
milestone = "M3"
size = "M"
role = "coordinator"
review = "deep"
gate = "owner"
depends = ["APP-02", "APP-03", "HOM-12", "HOM-13", "HOM-15", "HOM-16", "THM-03", "WGT-04", "ENG-02", "ENG-12", "ENG-13", "UIX-04", "UIX-22", "UIX-23", "REL-04", "UIX-15", "DIS-07", "HOM-17", "HOM-18"]
resources = [
  "apps/desktop/",
  "apps/web/",
  "crates/au-engine/tests/compose_home.rs",
  "crates/au-engine/src/compose/desktop.rs",
  "crates/au-engine/src/compose/web.rs",
]
requirements = ["R-HOM-01", "R-HOM-07", "R-Q-03"]
+++

# APP-04 · Lobby release for desktop and web

**Goal:** Everything of M3 together, on desktop and web, within budget.

**Read:** [architecture](../architecture.md), [quality](../quality.md), [lobby](../design/lobby.md)

## Tests first

- `compose_home`: start with a preset, play, edit, give a tile another action and the character a reaction with a GIF, build a widget, add a script widget, export, import on a fresh profile, compare. The imported lobby does only what was confirmed.
- Playwright: the same tour in Chrome.
- The perf harness passes for the lobby, memory and start rows.

## Build

- The lobby is the start page when `home.show_on_start` is on.
- Walk through every state in the table of `lobby.md`, and the three sample widgets in all seven skins. Every tile of the built-in presets opens a finished page.
- Connect `Hooks.reading`; index older tracks again once the dictionary is there.

## Verify

```sh
cargo test -p au-engine --locked --test compose_home
cargo run --release --manifest-path tools/perf/Cargo.toml
```

## Done when

- The M3 gate in `quality.md` passes. The owner built their own lobby and a widget of their own.

+++
id = "APP-05"
title = "Sound and discovery release"
milestone = "M5"
size = "S"
role = "coordinator"
review = "deep"
gate = "owner"
depends = ["APP-04", "DSP-03", "DSP-06", "ENG-03", "ENG-14", "ENG-15", "DIS-05", "UIX-14", "UIX-24", "UIX-25", "PLT-05"]
resources = [
  "apps/desktop/",
  "apps/web/",
  "crates/au-engine/src/compose/desktop.rs",
  "crates/au-engine/src/compose/web.rs",
  "crates/au-engine/tests/compose_sound.rs",
]
requirements = ["R-DSP-01", "R-SMT-01"]
+++

# APP-05 · Sound and discovery release

**Goal:** M5 in one app, on desktop and web.

**Read:** [quality](../quality.md), [architecture](../architecture.md)

## Tests first

- `compose_sound`: play with EQ, crossfade and ambient at once, no underrun; build a smart playlist; start a radio.
- Budgets still hold.

## Build

- Start `Extras` from PLT-05 on the desktop. Switch the feature `analysis` on there.
- On the web, analysis and Vibe Radio by sound are off; the everyday radio stays.

## Verify

```sh
cargo test -p au-engine --locked --test compose_sound
```

## Done when

- The M5 gate in `quality.md` passes.

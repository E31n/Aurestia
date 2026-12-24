+++
id = "APP-07"
title = "Extras release"
milestone = "M7"
size = "S"
role = "coordinator"
review = "standard"
gate = "owner"
depends = ["APP-06", "DIS-06", "UIX-26"]
resources = [
  "apps/desktop/",
  "apps/web/",
  "crates/au-engine/src/compose/desktop.rs",
  "crates/au-engine/src/compose/web.rs",
  "crates/au-engine/tests/compose_extras.rs",
]
requirements = ["R-MIX-01", "R-CNV-01"]
+++

# APP-07 · Extras release

**Goal:** M7 in one app, and every requirement checked one last time.

**Read:** [quality](../quality.md), [requirements](../requirements.md)

## Tests first

- `compose_extras`: a party playlist with automix on, a video canvas behind it, casting off and on.
- All budgets hold.

## Build

- Walk through `requirements.md` line by line on desktop and web. Every gap becomes a card.

## Verify

```sh
cargo test -p au-engine --locked --test compose_extras
```

## Done when

- The M7 gate in `quality.md` passes.

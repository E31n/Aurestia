+++
id = "APP-06"
title = "Connected release"
milestone = "M6"
size = "S"
role = "coordinator"
review = "deep"
gate = "owner"
depends = ["APP-05", "CON-03", "CON-04", "CON-05", "CON-06", "CON-07", "CON-08"]
resources = [
  "apps/desktop/",
  "apps/web/",
  "crates/au-engine/src/compose/desktop.rs",
  "crates/au-engine/src/compose/web.rs",
  "crates/au-engine/tests/compose_connect.rs",
]
requirements = ["R-CON-02", "R-CON-03", "R-CON-01"]
+++

# APP-06 · Connected release

**Goal:** M6 in one app.

**Read:** [quality](../quality.md), [architecture](../architecture.md)

## Tests first

- `compose_connect`: relay, desktop engine and web engine in one test; pair, move, control, room, leave.

## Build

- Wrap the desktop's audio in `CastSwitch`. Start the command line server from CON-07.
- The relay address is an optional last step of the first start.

## Verify

```sh
cargo test -p au-engine --locked --test compose_connect
```

## Done when

- The M6 gate in `quality.md` passes with two real devices.

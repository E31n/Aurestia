+++
id = "APP-03"
title = "Desktop app with servers, sync and offline"
milestone = "M2"
size = "M"
role = "coordinator"
review = "deep"
gate = "owner"
depends = ["APP-01", "SRC-06", "SRC-08", "SRC-09", "SRC-12", "LIB-11", "AUD-04", "ENG-08", "ENG-09", "ENG-10", "ENG-11", "UIX-05", "UIX-06", "UIX-12", "UIX-13", "PLT-03"]
resources = ["apps/desktop/", "crates/au-engine/src/compose/desktop.rs", "crates/au-engine/tests/compose_servers.rs"]
requirements = ["R-LIB-01", "R-SYN-01", "R-SYN-02", "R-SYN-03", "R-OFF-01"]
+++

# APP-03 · Desktop app with servers, sync and offline

**Goal:** The desktop app does everything M2 promises, against real servers.

**Read:** [architecture](../architecture.md), [quality](../quality.md)

## Tests first

- `compose_servers`: three sources at once (folder, Subsonic and Jellyfin fixtures) give one merged library; like, edit a playlist, download, go offline, play, come back; all servers end up right.
- `offline_only_makes_no_outside_request`: a recording proxy sees none.

## Build

- Register all provider factories, `Hooks.likes` and views. Folders now go through `SourceIntent`; remove `Desktop::add_folder` and keep what it added.
- Update `Settings → Network and privacy` texts to what really happens.

## Verify

```sh
cargo test -p au-engine --locked --test compose_servers
```

## Done when

- The M2 gate in `quality.md` passes with the owner's own servers.

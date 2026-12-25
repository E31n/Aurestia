+++
id = "APP-02"
title = "Web app"
milestone = "M2"
size = "M"
role = "coordinator"
review = "deep"
gate = "owner"
depends = ["APP-01", "ENG-16", "LIB-07", "AUD-04", "AUD-05", "PLT-06", "CON-01", "SRC-05", "SRC-07", "ENG-08", "ENG-09", "UIX-06", "SRC-14"]
resources = ["apps/web/", "deploy/", "crates/au-engine/src/compose/web.rs", ".github/workflows/web.yml"]
requirements = ["R-LIB-01", "R-OS-02", "R-Q-05"]
+++

# APP-02 · Web app

**Goal:** Open a link, log in to your server, listen.

**Read:** [architecture](../architecture.md), [quality](../quality.md), [decisions](../decisions.md)

## Interfaces

- `compose::web(...)` with the thread model SPK-02 chose (page and worker, connected by ENG-16), a `trunk` build, an installable page (manifest and service worker), and a container with relay and web app in `deploy/`.

## Tests first

With Playwright against the relay and `FixtureServer`:
- `log_in_search_play_seek` in Chrome and Firefox.
- `reload_continues_where_it_was`.
- `second_tab_explains_itself`.
- `size_budget`: fails above the number in `quality.md`.
- `works_offline_after_first_visit`: the app starts, saved songs play.

## Build

- GPUI gives a browser no accessible tree ([SPK-02](../spikes/SPK-02.md)): the player and the search need real controls next to the canvas. Fall back to WebGL without WebGPU.
- The relay gives the page its settings (`/aurestia.json`): `localFiles`, false unless `AURESTIA_LOCAL_FILES=on`, and `server`, an address to begin with (ADR-76). Without local files no screen offers a folder, and `au-provider-local` is not registered.
- What is not merged yet says "not here yet"; APP-04 completes the web app.
- Same `register` calls as the desktop app. If a screen needs a web-only branch, stop and ask: the point is that there is none.
- A loading page in plain HTML while the program downloads.
- The CJK font pack and the Japanese dictionary are separate files next to the app, fetched when first needed.
- `docker compose up` in `deploy/` starts relay and app; document the reverse proxy.
- `web.yml` builds the container for people without Docker. Started by hand; it publishes nothing.

## Verify

```sh
cd apps/web && trunk build --release && npx playwright test
```

## Done when

- The owner used it with their own server.

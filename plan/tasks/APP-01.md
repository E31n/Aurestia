+++
id = "APP-01"
title = "Desktop app, first playable version"
milestone = "M1"
size = "M"
role = "coordinator"
review = "deep"
gate = "owner"
depends = ["ENG-06", "ENG-07", "AUD-03", "SRC-03", "LIB-09", "THM-01", "PLT-01", "PLT-02", "UIX-03", "UIX-10", "UIX-11", "UIX-20", "UIX-21", "FND-05"]
resources = ["apps/desktop/", "crates/au-engine/src/compose/desktop.rs", "crates/au-engine/tests/compose_desktop.rs"]
requirements = ["R-LIB-01", "R-PLY-03", "R-OS-01"]
+++

# APP-01 · Desktop app, first playable version

**Goal:** A real player on Windows: pick a folder, browse, search, play, close, continue.

**Read:** [architecture](../architecture.md), [quality](../quality.md), [app](../design/app.md)

## Interfaces

`compose::desktop(paths) -> Desktop { engine: Arc<dyn EngineApi>, … }`: real store, audio, local source, media keys. `Desktop::add_folder(path)` scans through `Ingest` directly, because `SourceIntent` arrives with ENG-08; APP-03 removes it.

## Tests first

- `compose_desktop`: temporary folder with 30 generated files; scan, search, play 3 s through `NullSink`, restart, position restored.
- `cold_start_budget`: logs the time to the first painted frame; fails above 2 s in release.

## Build

- The first thing `main` does is to install `ring` as the default of `rustls` ([why](../dependencies.md)).
- Replace the smoke window with `Shell` and every `register` function.
- First start: one page with "Choose a music folder". The real onboarding is UIX-06.
- `--portable`, `--data-dir`, `--log debug` flags.
- Fix small integration problems here. Bigger ones go back to the owning task as a new card.

## Verify

```sh
cargo test -p au-engine --locked --test compose_desktop
cargo run -p aurestia-desktop --release
```

## Done when

- The M1 gate in `quality.md` passes on the owner's PC with real music, and the owner has used it for a day.

+++
id = "PLT-01"
title = "Media keys and system player"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-platform/src/media_controls/", "crates/au-platform/tests/media_controls.rs"]
requirements = ["R-OS-01"]
+++

# PLT-01 · Media keys and system player

**Goal:** The keyboard, the lock screen and the system volume pop-up control Aurestia.

**Read:** [04-engine](../contracts/04-engine.md), [architecture](../architecture.md)

## Interfaces

`MediaControls::start(engine: Arc<dyn EngineApi>, window: Option<RawHandle>, covers: impl CoverPath) -> Result<Self, CoreError>` for Windows (SMTC), Linux (MPRIS) and macOS.

## Tests first

Against a fake system layer:
- `slice_to_metadata`: title, artist, album, cover, duration, position, state; nothing playing clears it.
- `buttons_to_intents`: play, pause, toggle, next, previous, seek, set position, volume (MPRIS), raise, quit.
- `no_spam`: position is sent on play, pause, seek and track change only, not 4 times a second.

## Build

- `souvlaki` 0.9.3. Windows needs the window handle; Linux uses `use_zbus`.
- SMTC wants a file or `http` cover; pass the cached file path.
- MPRIS name `org.mpris.MediaPlayer2.aurestia`. `souvlaki` 0.9.3 has no `TrackList` and always the same track id (read in its source); that is enough for all common panels. Loop and shuffle only if it passes them on.

## Verify

```sh
cargo test -p au-platform --locked --test media_controls
```

## Done when

- Manual check on Windows: media keys and the system pop-up work while the window is minimised.

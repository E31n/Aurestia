+++
id = "PLT-05"
title = "Desktop extras"
milestone = "M5"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-05", "PLT-02"]
resources = [
  "crates/au-platform/src/tray/",
  "crates/au-platform/src/hotkeys/",
  "crates/au-platform/src/discord/",
  "crates/au-platform/tests/extras.rs",
  "ui/au-ui-shell/src/mini/",
  "ui/au-ui-shell/i18n/en/mini.ftl",
  "ui/au-ui-shell/tests/mini.rs",
]
requirements = ["R-OS-04"]
+++

# PLT-05 · Desktop extras

**Goal:** Aurestia at hand while you do something else.

**Read:** [04-engine](../contracts/04-engine.md), [10-ui](../contracts/10-ui.md)

## Interfaces

`Extras::start(engine) -> Result<Extras, CoreError>` with tray icon and menu, global shortcuts and Discord presence. Mini player window (always on top, 320 × 96, and a tiny one). Settings page "Desktop".

## Tests first

- `closing_to_tray_is_a_choice`, asked once (`desktop.close_action`).
- `shortcut_conflict_is_reported`.
- `discord_off_by_default`; shows title and artist only, clears on pause and exit, waits quietly when Discord is not running.
- `mini_player_remembers_its_place`.
- `closed_to_tray_still_listens`: a `UiRequest` from a shortcut or the command line opens the window again.

## Build

- Discord: at most one update every 15 s; no cover upload anywhere and no private/local server URLs in IPC messages.
  When `discord.presence` is enabled and not offline-only, look up a public HTTPS cover URL via ADR-65 (`CoverSearch::find`, checking `found_covers` first and caching misses for 30 days). Re-validate the URL as a public HTTPS address before putting it in `assets.large_image` (with `assets.large_text` set to album or title); when no cover is found, fall back to `ui.discord.default_image` if set or omit `large_image` so Discord shows the application's default logo.
- Tray entries and global shortcuts are actions ([07-widgets](../contracts/07-widgets.md#actions)), sent with `HomeIntent::Act`. A shortcut can therefore do anything a tile can.

## Verify

```sh
cargo test -p au-platform --locked --test extras
cargo test -p au-ui-shell --locked --test mini
```

## Done when

- Manual check on Windows.

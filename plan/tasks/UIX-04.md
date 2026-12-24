+++
id = "UIX-04"
title = "Command palette and shortcuts"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-03"]
resources = [
  "ui/au-ui-shell/src/palette/",
  "ui/au-ui-shell/src/keymap/",
  "ui/au-ui-shell/i18n/en/palette.ftl",
  "ui/au-ui-shell/tests/palette.rs",
  "ui/au-ui-shell/tests/shots/palette/",
]
requirements = ["R-UI-03", "R-Q-02"]
+++

# UIX-04 · Command palette and shortcuts

**Goal:** Anything in two seconds without the mouse.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md)

## Interfaces

The palette view and the key handling for every `Command` in the registry, plus settings, presets and library results. Changed shortcuts are saved under `ui.shortcuts`.

## Tests first

- `first_results_within_a_frame`: commands and settings are matched locally; library results follow.
- `prefixes`: `>` commands, `@` artists, `#` playlists, `:` settings.
- `recent_first_when_empty`.
- `shortcuts_can_be_changed`, conflicts are shown, reset works.
- `help_lists_all_shortcuts` with `Ctrl+/`.
- `text_fields_win`: single-letter shortcuts do nothing while typing.

## Build

- Match with the same scorer as search.
- Defaults: Space, `Ctrl+K`, `Ctrl+F`, `Ctrl+L` lobby, `J`/`K` next and previous, `L` like, `M` mute, arrows seek 5 s, `Shift`+arrows volume.

## Verify

```sh
cargo test -p au-ui-shell --locked --test palette
```

## Done when

- Works with `FakeEngine`.

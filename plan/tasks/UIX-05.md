+++
id = "UIX-05"
title = "Settings"
milestone = "M2"
size = "M"
role = "secondary"
review = "standard"
gate = "none"
depends = ["UIX-03"]
resources = [
  "ui/au-ui-shell/src/settings/",
  "ui/au-ui-shell/i18n/en/settings.ftl",
  "ui/au-ui-shell/tests/settings.rs",
  "ui/au-ui-shell/tests/shots/settings/",
]
requirements = ["R-Q-04", "R-NET-01"]
+++

# UIX-05 · Settings

**Goal:** Every setting is easy to find, explained in one line, and easy to undo.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md)

## Interfaces

View for `Settings`, showing every registered `SettingsPage`. This task brings Playback, Lyrics, Appearance, Scrobbling, Downloads and storage, Network and privacy, Shortcuts, About. Other tasks register theirs: Sources (UIX-06), Lobby and widgets (HOM-16), Sound (UIX-24), Connect (CON-08).

## Tests first

- `search_finds_by_label_and_help_text`.
- `reset_single_setting`.
- `privacy_lists_every_service`: compares the page with the `Service` enum; a service without a row fails the test. Every widget that may use the network has a row of its own.
- `offline_only_disables_the_rest`.
- `logins`: ListenBrainz with a token, Last.fm through the browser, each with its state and a way out.
- `about_shows_licences` from a generated file.

## Build

- Pages are described as data (label, help, control, key); the renderer draws them.

## Verify

```sh
cargo test -p au-ui-shell --locked --test settings
```

## Done when

- Every `SettingKey` with a user meaning appears exactly once.

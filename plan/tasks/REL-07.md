+++
id = "REL-07"
title = "User guide"
milestone = "M3"
size = "S"
role = "secondary"
review = "standard"
gate = "none"
depends = ["APP-04"]
resources = ["docs/"]
requirements = ["R-Q-04"]
+++

# REL-07 · User guide

**Goal:** Answers for people, in plain words.

**Read:** [lobby](../design/lobby.md), [app](../design/app.md), [09-source-plugin](../contracts/09-source-plugin.md), [07-widgets](../contracts/07-widgets.md)

## Tests first

- `every_setting_is_explained`: compares setting keys with the guide.
- Links work.

## Build

- Pages: install, add your music, the lobby, make a skin, make a widget, connect a plugin, lyrics, offline, privacy, shortcuts, self-hosting the web app, problems.
- Pictures use generated covers and built-in art only.

## Verify

```sh
python docs/check.py
```

## Done when

- A person who has never seen the app set it up with the guide alone.

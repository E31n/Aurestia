+++
id = "UIX-13"
title = "Downloads page and version picker"
milestone = "M2"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-02"]
resources = [
  "ui/au-ui-library/src/downloads/",
  "ui/au-ui-library/src/versions/",
  "ui/au-ui-library/i18n/en/downloads.ftl",
  "ui/au-ui-library/tests/downloads.rs",
  "ui/au-ui-library/tests/shots/downloads/",
]
requirements = ["R-OFF-01", "R-LIB-05"]
+++

# UIX-13 · Downloads page and version picker

**Goal:** See what is saved, how much space it takes, and which version of a song plays.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md)

## Interfaces

View for `Downloads`, and `version_sheet(track)` for menus.

## Tests first

- `space_adds_up`: downloads, cache and free space.
- `failed_items_say_why` and can be retried. Stopping or deleting one names its version.
- `pick_version` and `split_version` send the right intents; the current one is marked.

## Build

- Show source, format, bitrate and size for each version.

## Verify

```sh
cargo test -p au-ui-library --locked --test downloads
```

## Done when

- Works with `FakeEngine`.

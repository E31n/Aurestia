+++
id = "UIX-06"
title = "First start and source manager"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-05"]
resources = [
  "ui/au-ui-shell/src/onboarding/",
  "ui/au-ui-shell/src/sources/",
  "ui/au-ui-shell/i18n/en/sources.ftl",
  "ui/au-ui-shell/tests/onboarding.rs",
  "ui/au-ui-shell/tests/shots/onboarding/",
]
requirements = ["R-SRC-03", "R-SRC-01", "R-LIB-02"]
+++

# UIX-06 · First start and source manager

**Goal:** From first start to first song in under a minute.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md), [02-provider](../contracts/02-provider.md)

## Interfaces

Views for `Onboarding` and `Sources`; the latter also as a settings page.

## Tests first

- `three_ways`: local, server, both. Each ends on the home page with a scan running.
- `connection_problems_are_named`: every `ErrorCode` the test can return has its own text and a next step. An unknown certificate shows its fingerprint and "Trust it".
- `password_field_is_not_in_any_slice_or_picture`.
- `toggle_and_reorder_sources`.
- `plugin_address`: pasting a plugin URL shows its name and what it can do before adding.
- On the web, "On this computer" explains what the browser allows.

## Build

- The test runs by itself 600 ms after the last change, and once more on "Add".

## Verify

```sh
cargo test -p au-ui-shell --locked --test onboarding
```

## Done when

- Works with `FakeEngine`, including slow and failing servers.

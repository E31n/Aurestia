+++
id = "AND-11"
title = "Android first start, sources and settings"
milestone = "M4"
size = "M"
role = "secondary"
review = "standard"
gate = "none"
depends = ["AND-03"]
resources = ["android/feature-settings/"]
requirements = ["R-SRC-01", "R-SRC-03", "R-LIB-02", "R-NET-01", "R-Q-04", "R-QUE-01"]
+++

# AND-11 · Android first start, sources and settings

**Goal:** Set up in a minute, change anything later.

**Read:** [app](../design/app.md), [04-engine](../contracts/04-engine.md), [02-provider](../contracts/02-provider.md)

## Interfaces

Screens for Onboarding, Sources, Settings, Network and privacy, About.

## Tests first

- `three_ways`, `connection_problems_are_named`, `plugin_address`, as on desktop.
- `music_permission_denied` offers picking folders instead.
- `every_setting_key_appears_once`.
- `privacy_lists_every_service`.

## Build

- Local music: the media permission plus chosen folders. Explain why before asking. The core's folder source reads normal paths, which Android allows for audio from version 11; before that use the storage permission `[verify]`.
- Offer to turn off battery optimisation only after playback was stopped by it.

## Verify

```sh
cd android && ./gradlew :feature-settings:testDebugUnitTest
```

## Done when

- Works with `FakeCore`.

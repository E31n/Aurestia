+++
id = "AND-16"
title = "Android Auto and launcher widget"
milestone = "M7"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["AND-13"]
resources = ["android/auto/", "android/glance/"]
requirements = ["R-AUT-01"]
+++

# AND-16 · Android Auto and launcher widget

**Goal:** Safe in the car, handy on the launcher.

**Read:** [04-engine](../contracts/04-engine.md), [app](../design/app.md)

## Tests first

- `browse_tree`: recent, playlists, albums, downloads; at most 4 levels.
- `voice_search` plays the best match.
- `driving_limits` are respected.
- `glance_widget_in_three_sizes` updates on song change only.

## Build

- The library session of Media3. No lobby in the car.

## Verify

```sh
cd android && ./gradlew :auto:testDebugUnitTest :glance:testDebugUnitTest
```

## Done when

- Checked with the desktop head unit.

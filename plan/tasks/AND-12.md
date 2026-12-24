+++
id = "AND-12"
title = "Android downloads and network"
milestone = "M4"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["AND-01", "ENG-10"]
resources = ["android/offline/", "android/core-bridge/src/main/kotlin/dev/aurestia/bridge/network/"]
requirements = ["R-OFF-01", "R-OFF-02", "R-OFF-03", "R-NET-01"]
+++

# AND-12 · Android downloads and network

**Goal:** Downloads finish by themselves, and mobile data is respected.

**Read:** [04-engine](../contracts/04-engine.md), [03-audio](../contracts/03-audio.md)

## Interfaces

`DownloadWorker`, the real `Platform::network` (replaces AND-01's stub in its own package), storage choice (internal or SD card).

## Tests first

- `continues_after_reboot`.
- `waits_for_wifi`, unless allowed; `stops_when_metered_starts`.
- `one_notification` for everything, with progress and cancel.
- `sd_card_removed` marks files missing, and they return with the card.

## Build

- WorkManager as a long-running worker; the core does the downloading.

## Verify

```sh
cd android && ./gradlew :offline:testDebugUnitTest
```

## Done when

- 200 songs download with the screen off.

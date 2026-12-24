+++
id = "AND-15"
title = "Android connect and cast"
milestone = "M6"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["AND-13", "CON-03", "CON-04", "CON-06"]
resources = ["android/feature-connect/", "crates/au-engine/src/compose/android.rs"]
requirements = ["R-CON-01", "R-CON-02", "R-CON-03"]
+++

# AND-15 · Android connect and cast

**Goal:** The phone is a remote, a speaker and a guest.

**Read:** [04-engine](../contracts/04-engine.md), [app](../design/app.md), [03-audio](../contracts/03-audio.md)

## Tests first

- `take_over_from_the_desktop` from the notification.
- `volume_keys_control_the_remote_device`.
- `room_links_open_the_app`, and the web app when it is not installed.
- `qr_scanner_asks_for_the_camera_only_then`.
- `finding_devices_stops_with_the_screen`: the multicast lock is held only while the list is open.

## Build

- Casting uses `CastSwitch` around the Kotlin backend.

## Verify

```sh
cd android && ./gradlew :feature-connect:testDebugUnitTest
```

## Done when

- Works with a desktop on the same relay.

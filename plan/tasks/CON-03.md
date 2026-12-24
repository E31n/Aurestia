+++
id = "CON-03"
title = "Handoff and remote control"
milestone = "M6"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["CON-02", "ENG-05"]
resources = [
  "crates/au-connect/src/handoff/",
  "crates/au-connect/tests/handoff.rs",
  "crates/au-engine/src/handlers/connect/",
  "crates/au-engine/tests/connect.rs",
]
requirements = ["R-CON-02"]
+++

# CON-03 · Handoff and remote control

**Goal:** Walk out of the door and the song comes along.

**Read:** [04-engine](../contracts/04-engine.md), [02-provider](../contracts/02-provider.md)

## Interfaces

`handlers::connect`: `ConnectIntent` except the room intents, and `ConnectSlice` except `room`.

## Tests first

With two engines on fakes:
- `move_queue_and_position`: at most 300 ms apart from where it was; the other device pauses first.
- `remote_control`: play, next, volume, seek and queue changes act there; the slice here shows the other device's state.
- `missing_songs_are_skipped_and_named`.
- `versions_differ_per_device`: a local FLAC there becomes the server stream here.
- `device_disappears`: control returns with a notice.

## Build

- Match songs by server item when both know the server, then by `MatchKey`.
- Servers with a shared play queue (`indexBasedQueue`) are used as a second way when there is no relay.

## Verify

```sh
cargo test -p au-connect --locked --test handoff
cargo test -p au-engine --locked --test connect
```

## Done when

- Works between the desktop app and the web app.

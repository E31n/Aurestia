+++
id = "CON-04"
title = "Listen Together"
milestone = "M6"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["CON-02", "ENG-05"]
resources = [
  "crates/au-connect/src/together/",
  "crates/au-connect/tests/together.rs",
  "crates/au-engine/src/handlers/together/",
  "crates/au-engine/tests/together.rs",
]
requirements = ["R-CON-03"]
+++

# CON-04 · Listen Together

**Goal:** Send a link; friends hear the same moment of the same song.

**Read:** [04-engine](../contracts/04-engine.md), [decisions](../decisions.md)

## Interfaces

`handlers::together`: `CreateRoom`, `JoinRoom`, `LeaveRoom`, `SetRoom`, and `ConnectSlice.room`.

## Tests first

- `within_80_ms`: three clients with different delays and clock drift stay together for 10 minutes.
- `late_joiner_lands_in_the_middle`.
- `slow_client_does_not_stop_the_room`.
- `guests_can_add_or_only_listen`.
- `host_leaves`: the next person becomes host, or the room ends, as chosen.
- `audio_source_is_explicit`: guests play their own copy when they have the song. The host's audio is relayed only when the host turned it on.

## Build

- Clock offset from repeated pings; correct small drift by ±0.5 % speed, large drift by a seek.
- Relaying the host's audio is for people who may share it. Off by default, with that sentence next to the switch.

## Verify

```sh
cargo test -p au-connect --locked --test together
cargo test -p au-engine --locked --test together
```

## Done when

- Works between two browsers with nothing installed.

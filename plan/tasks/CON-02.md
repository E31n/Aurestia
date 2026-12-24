+++
id = "CON-02"
title = "Connecting devices: protocol and rooms"
milestone = "M6"
size = "L"
role = "developer"
review = "deep"
gate = "owner"
depends = ["CON-01", "SRC-01"]
resources = [
  "crates/au-connect/src/protocol/",
  "crates/au-connect/src/link/",
  "crates/au-connect/tests/protocol.rs",
  "crates/au-connect/README.md",
  "apps/relay/src/rooms/",
  "apps/relay/tests/rooms.rs",
]
requirements = ["R-CON-02", "R-CON-03"]
+++

# CON-02 · Connecting devices: protocol and rooms

**Goal:** Devices of one person, and friends in a room, talk through the relay without the relay understanding them.

**Read:** [04-engine](../contracts/04-engine.md), [decisions](../decisions.md), [01-core](../contracts/01-core.md)

## Interfaces

`Link::connect(relay, key) -> Link`, `Link::{send(Message), messages(), peers()}`, typed `Message`s for handoff, control and rooms, and the relay's `/ws` endpoint. `ConnectIntent` and `ConnectSlice` are already in the contract.

## Tests first

- `relay_sees_only_noise`: recorded traffic contains no title, name or address.
- `replay_and_reorder_are_refused`.
- `reconnect_resumes` within 3 s without lost messages.
- `versions_differ`: a newer device talks the older version.
- `relay_limits`: message size, rate, 32 devices per group, rooms close 10 minutes after the last person left.
- `songs_travel_as_match_keys`, never as local ids or server addresses.

## Build

- A 256-bit key per group or room. It is in the link after `#`, so it never reaches a server. Messages: XChaCha20-Poly1305 with counters. The relay knows only a hash of the key.
- No accounts and nothing stored on the relay.
- On the same network, desktops and phones also find each other with mDNS and talk directly.

## Verify

```sh
cargo test -p au-connect --locked --test protocol
cargo test -p aurestia-relay --locked --test rooms
```

## Done when

- The owner approved the threat notes in `crates/au-connect/README.md`.

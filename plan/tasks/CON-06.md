+++
id = "CON-06"
title = "Casting to Chromecast"
milestone = "M6"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["CON-05"]
resources = ["crates/au-cast/src/chromecast/", "crates/au-cast/tests/chromecast.rs"]
requirements = ["R-CON-01"]
+++

# CON-06 · Casting to Chromecast

**Goal:** Play on Google speakers and TVs.

**Read:** [03-audio](../contracts/03-audio.md)

## Interfaces

`chromecast::Finder` implementing `CastFinder`.

## Tests first

With a fake receiver:
- `connect_load_queue_next_stop`.
- `cover_and_title_on_tv`.
- `reconnects_to_a_running_session`.
- `volume_belongs_to_the_device`.

## Build

- `rust_cast` asks `rustls` for the default crypto library of the program, see [dependencies](../dependencies.md). The test installs `ring` like the apps do.
- `rust_cast` with the default media receiver, found with `mdns-sd`. Songs come from `serve/`, or straight from the server when the device can reach it without our password in the link.

## Verify

```sh
cargo test -p au-cast --locked --test chromecast
```

## Done when

- Checked with one real device, or marked unconfirmed.

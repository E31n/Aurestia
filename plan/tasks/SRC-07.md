+++
id = "SRC-07"
title = "Jellyfin: connect, scan, stream"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["SRC-01", "FND-04"]
resources = ["crates/au-provider-jellyfin/"]
requirements = ["R-LIB-01", "R-SRC-01"]
+++

# SRC-07 · Jellyfin: connect, scan, stream

**Goal:** A Jellyfin music library appears, plays and seeks like local music.

**Read:** [02-provider](../contracts/02-provider.md)

## Interfaces

`JellyfinProvider::new(cfg, secret, net, rt)` with `health`, `scan`, `resolve`, `cover`, `search`; other methods routed to modules for SRC-08.

## Tests first

- `login_then_token`: user name and password are used once; only the token is kept.
- `health_names_the_problem`, as in SRC-05.
- `incremental_scan` by `MinDateLastSaved`.
- `maps_everything`: ticks to milliseconds, album artists, normalisation gain, provider ids, disc numbers.
- `stream_request`: direct file when allowed; otherwise a transcoded stream with the wanted codec and bitrate.

## Build

- Check every endpoint and field against the OpenAPI file of the pinned server version and list them in the crate's README `[verify]`.
- `Authorization: MediaBrowser Client="Aurestia", Device="…", DeviceId="…", Version="…", Token="…"`.
- Music libraries only. Ask for the needed fields, not all.

## Verify

```sh
cargo test -p au-provider-jellyfin --locked
```

## Done when

- Works against a local Jellyfin container.

+++
id = "SRC-05"
title = "Subsonic and Navidrome: connect, scan, stream"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["SRC-01", "FND-04"]
resources = ["crates/au-provider-subsonic/"]
requirements = ["R-LIB-01", "R-SRC-01"]
+++

# SRC-05 · Subsonic and Navidrome: connect, scan, stream

**Goal:** A Navidrome library appears, plays and seeks like local music.

**Read:** [02-provider](../contracts/02-provider.md)

## Interfaces

`SubsonicProvider::new(cfg, secret, net, rt)` implementing `health`, `scan`, `resolve`, `cover`, `search`. The other trait methods are routed to modules SRC-06 fills.

## Tests first

Against `FixtureServer` with recorded, anonymised replies:
- `health_names_the_problem`: wrong password, not a Subsonic server, too old, certificate problem.
- `reads_extensions_not_names`: features come from `getOpenSubsonicExtensions`.
- `api_key_or_token`: API key when offered, else salted token; the password is never in a URL.
- `incremental_scan`: unchanged albums are not fetched again; `getScanStatus` decides whether to look at all.
- `maps_everything`: disc, artists list, replay gain, MusicBrainz ids, compilation, codec, bit depth.
- `stream_request`: original quality without parameters; capped quality asks for Opus with `maxBitRate`; seeking a transcoded stream uses `timeOffset` when `transcodeOffset` exists.

## Build

- JSON only. `formPost` when offered, so parameters stay out of server logs.
- Scan with `getAlbumList2` in pages of 500 plus `getAlbum`, 4 at once.
- Send `transcoding` decisions through `getTranscodeDecision` when the server offers it.

## Verify

```sh
cargo test -p au-provider-subsonic --locked
```

## Done when

- Works against the owner's or a demo Navidrome; note its version in the summary.

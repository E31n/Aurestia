+++
id = "SRC-08"
title = "Jellyfin: likes, playlists, reports, lyrics"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["SRC-07"]
resources = ["crates/au-provider-jellyfin/"]
requirements = ["R-SYN-01", "R-SYN-02", "R-SYN-03", "R-LYR-01"]
+++

# SRC-08 · Jellyfin: likes, playlists, reports, lyrics

**Goal:** Favourites, playlists, play state and lyrics go both ways.

**Read:** [02-provider](../contracts/02-provider.md), [08-lyrics](../contracts/08-lyrics.md)

## Interfaces

The remaining `MediaProvider` methods for Jellyfin.

## Tests first

- `favourites_and_ratings`: favourites both ways; no star ratings, so the capability is off.
- `playlist_edit_uses_entry_ids`: moving and removing work with duplicates.
- `playback_session`: start, progress every 10 s and on pause, stop. The server counts one play.
- `lyrics_ticks`: line times convert correctly; unsynced lyrics are `SyncLevel::None`.
- `similar_items`.

## Build

- Reports carry the same `PlaySessionId` from start to stop.

## Verify

```sh
cargo test -p au-provider-jellyfin --locked
```

## Done when

- Every capability bit is true only when a test covers it.

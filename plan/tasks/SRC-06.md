+++
id = "SRC-06"
title = "Subsonic and Navidrome: likes, playlists, reports, lyrics, similar"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["SRC-05"]
resources = ["crates/au-provider-subsonic/"]
requirements = ["R-SYN-01", "R-SYN-02", "R-SYN-03", "R-LYR-01"]
+++

# SRC-06 · Subsonic and Navidrome: likes, playlists, reports, lyrics, similar

**Goal:** Everything the server knows about the user goes both ways.

**Read:** [02-provider](../contracts/02-provider.md), [08-lyrics](../contracts/08-lyrics.md)

## Interfaces

The remaining `MediaProvider` methods for Subsonic.

## Tests first

- `star_and_rating`: `star`, `unstar`, `setRating` with 0 to clear.
- `playlist_replace_is_atomic_enough`: `createPlaylist` with the id and all songs; long lists go through a form body.
- `report_uses_best_api`: `reportPlayback` when offered, else `scrobble` with `submission=false`, then `true`.
- `word_lyrics`: `enhanced=true` gives word timing; the inclusive `byteEnd` becomes exclusive; a multi-byte text is cut on character boundaries.
- `similar`: `getSonicSimilarTracks` with the extension, else `getSimilarSongs2`.
- `old_server_degrades`: a plain Subsonic server reports fewer capabilities, no errors.

## Build

- `capabilities()` is computed once per connection and refreshed with `health`.

## Verify

```sh
cargo test -p au-provider-subsonic --locked
```

## Done when

- Every capability bit is true only when a test covers it.

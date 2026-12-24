+++
id = "UIX-12"
title = "Playlists and liked songs"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-02"]
resources = [
  "ui/au-ui-library/src/playlists/",
  "ui/au-ui-library/i18n/en/playlists.ftl",
  "ui/au-ui-library/tests/playlists.rs",
  "ui/au-ui-library/tests/shots/playlists/",
]
requirements = ["R-SYN-02", "R-SYN-01"]
+++

# UIX-12 · Playlists and liked songs

**Goal:** Make and shape playlists by dragging.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md)

## Interfaces

Views for `Playlists` and `Playlist`, including the "Liked songs" entry.

## Tests first

- `drop_position`: dropping between rows sends the right index, also at both ends and for several songs.
- `conflict_banner` offers both choices and shows what differs.
- `sync_badges`: local, synced, waiting, conflict.
- `sorting_is_only_a_view`: reordering is off while sorted, with a hint.

## Build

- Reuse `TrackList` and `DragTracks`.

## Verify

```sh
cargo test -p au-ui-library --locked --test playlists
```

## Done when

- Works with `FakeEngine`.

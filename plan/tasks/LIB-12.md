+++
id = "LIB-12"
title = "Playlists that sync both ways"
milestone = "M2"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["LIB-05", "LIB-06", "LIB-08"]
resources = ["crates/au-library/src/playlist_sync/", "crates/au-library/tests/playlist_sync.rs"]
requirements = ["R-SYN-02"]
+++

# LIB-12 · Playlists that sync both ways

**Goal:** Edit a playlist on two devices and keep both edits.

**Read:** [02-provider](../contracts/02-provider.md), [05-store](../contracts/05-store.md), [04-engine](../contracts/04-engine.md)

## Interfaces

`PlaylistSync::{pull(source), push(id), resolve(id, Choice)}` and `merge(base, mine, theirs) -> Merge { items, conflicts }`.

## Tests first

- `both_added`: base ABC, mine ABCX, theirs ABCY gives ABC then X and Y.
- `removed_here_moved_there`: the removal wins.
- `reorder_wins_over_append`: my order plus their new songs at the end.
- `deleted_remotely_edited_here`: nothing is deleted; the playlist becomes `Conflict` and the user chooses.
- `mixed_sources`: a server playlist with a local-only song keeps it locally, and says it is not on the server.
- `lost_update_is_retried`: a changed revision triggers pull, merge, push again.

## Build

- `PlaylistSync` sends its own outbox lane, like `LikeSync`.
- Three-way merge over item keys with `base_json` as the last agreed state. Duplicates count as separate items.
- Servers without revisions: compare the item list before writing.

## Verify

```sh
cargo test -p au-library --locked --test playlist_sync
```

## Done when

- A property test shows merging never loses a song that nobody removed.

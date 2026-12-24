+++
id = "AND-05"
title = "Android library, search, playlists, downloads"
milestone = "M4"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["AND-03"]
resources = ["android/feature-library/"]
requirements = ["R-LIB-01", "R-LIB-03", "R-LIB-04", "R-LIB-05", "R-LIB-06", "R-SYN-02", "R-OFF-01"]
+++

# AND-05 · Android library, search, playlists, downloads

**Goal:** Everything from the desktop library, made for thumbs.

**Read:** [app](../design/app.md), [04-engine](../contracts/04-engine.md), [10-ui](../contracts/10-ui.md)

## Interfaces

Module `:feature-library`. Screens for Tracks, Albums, Album, Artists, Artist, Folders, Search, Playlists, Playlist, Downloads, Versions.

## Tests first

- One test per screen: slice or query in, content shown, main action sends the right intent.
- `swipe_right_queues_swipe_left_likes`, both optional.
- `multi_select_by_long_press`.
- `playlist_reorder_by_handle`.
- `fast_scroller_with_letters`.

## Build

- Search field has focus and keyboard at once. Results appear while typing.

## Verify

```sh
cd android && ./gradlew :feature-library:testDebugUnitTest
```

## Done when

- Works with `FakeCore`, phone and tablet.

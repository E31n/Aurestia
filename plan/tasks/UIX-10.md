+++
id = "UIX-10"
title = "Songs, albums and artists"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-02"]
resources = [
  "ui/au-ui-library/src/tracks/",
  "ui/au-ui-library/src/albums/",
  "ui/au-ui-library/src/artists/",
  "ui/au-ui-library/i18n/en/library.ftl",
  "ui/au-ui-library/tests/library.rs",
  "ui/au-ui-library/tests/shots/library/",
  "ui/au-ui-library/examples/library.rs",
]
requirements = ["R-LIB-01", "R-LIB-03"]
+++

# UIX-10 · Songs, albums and artists

**Goal:** Browse the whole library the usual ways.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md)

## Interfaces

Views for `Tracks`, `Albums`, `Album`, `Artists`, `Artist`.

## Tests first

- `double_click_plays_from_here`: sends `Queue::Play` with the right target and start, in the list's current sort order.
- `album_groups_by_disc` and shows headers only when there are two or more.
- `artist_page_sections`: top songs, albums, appears on.
- `compilation_shows_track_artists`.
- `revision_change_refetches_and_keeps_scroll`.
- Empty library shows a way to add music.

## Build

- Sort and grid size are remembered per view under `ui.<name>`.
- Album page tints its header with the cover's palette.

## Verify

```sh
cargo test -p au-ui-library --locked --test library
```

## Done when

- All five views work in `cargo run -p au-ui-library --example library` with `FakeEngine`.

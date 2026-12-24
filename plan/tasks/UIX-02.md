+++
id = "UIX-02"
title = "UI kit: covers, track lists, drag and drop"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-01"]
resources = [
  "ui/au-ui-kit/src/cover/",
  "ui/au-ui-kit/src/track_list/",
  "ui/au-ui-kit/src/grid/",
  "ui/au-ui-kit/tests/lists.rs",
  "ui/au-ui-kit/tests/shots/lists/",
]
requirements = ["R-LIB-01"]
+++

# UIX-02 · UI kit: covers, track lists, drag and drop

**Goal:** Smooth lists of 50 000 songs and covers that never flicker.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md)

## Interfaces

```rust
pub fn cover(id: Option<CoverId>, size: Pixels) -> Cover;                       // placeholder → crossfade; decoded at display size; memory cache 96 MB
pub struct TrackList; impl TrackList { pub fn new(source: impl PageSource, columns: Vec<Column>, cx: &UiCx) -> Self; }    // PageSource loads pages through `Query`
pub fn track_menu(ids: Vec<TrackId>, cx: &UiCx) -> Menu;                          // play, next, queue, like, add to playlist, go to album or artist, versions, download
pub struct CoverGrid;   pub struct DragTracks(pub Vec<TrackId>);
```

## Tests first

- `scrolls_50k_rows`: jumping to the end loads at most 3 pages and paints within 2 frames of the data.
- `selection_model`: click, Ctrl+click, Shift+click, Ctrl+A, arrows, across pages.
- `menu_dispatches_right_intents`.
- `playing_row_is_marked` and moves when the song changes, without reloading the list.
- `cover_cancels_when_scrolled_away`.

## Build

- Rows are fixed height. Pages of 200, at most 5 kept.
- Column widths, order and visibility are saved per list under `ui.<name>`.

## Verify

```sh
cargo test -p au-ui-kit --locked --test lists
```

## Done when

- Scrolling a 50 000-row list stays at 60 fps in release on the owner's PC.

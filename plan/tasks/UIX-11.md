+++
id = "UIX-11"
title = "Folders and search results"
milestone = "M1"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-02"]
resources = [
  "ui/au-ui-library/src/folders/",
  "ui/au-ui-library/src/search/",
  "ui/au-ui-library/i18n/en/find.ftl",
  "ui/au-ui-library/tests/find.rs",
  "ui/au-ui-library/tests/shots/find/",
]
requirements = ["R-LIB-04", "R-LIB-06"]
+++

# UIX-11 · Folders and search results

**Goal:** Find music by where it is on disk, or by typing anything.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md)

## Interfaces

Views for `Folders` and `Search`.

## Tests first

- `folder_breadcrumb_navigation` including back and forward.
- `play_folder_recursively`.
- `typing_is_debounced_and_latest_wins`: an old slow answer never replaces a newer one.
- `live_sources_answer_one_by_one`: each source that is not indexed gets a section of its own that fills when it answers, or says why not. The library's results never wait for it. Their covers come through `RemoteCover`. A result the library already has shows its like and opens the same menu; any other can be liked, added and downloaded as well.
- `sections_and_keyboard`: arrows move through all sections; Enter plays or opens.
- `lyric_hit_seeks`: choosing a lyric line plays the song from that line.

## Build

- Debounce 40 ms. Keep showing old results until new ones arrive.
- Highlight what matched.

## Verify

```sh
cargo test -p au-ui-library --locked --test find
```

## Done when

- Both views work with `FakeEngine`.

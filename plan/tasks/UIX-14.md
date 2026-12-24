+++
id = "UIX-14"
title = "Smart playlist builder"
milestone = "M5"
size = "S"
role = "secondary"
review = "standard"
gate = "none"
depends = ["UIX-12"]
resources = [
  "ui/au-ui-library/src/smart/",
  "ui/au-ui-library/i18n/en/smart.ftl",
  "ui/au-ui-library/tests/smart.rs",
  "ui/au-ui-library/tests/shots/smart/",
]
requirements = ["R-SMT-01"]
+++

# UIX-14 · Smart playlist builder

**Goal:** Build a rule in plain language and see the result at once.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md)

## Interfaces

`smart_editor(playlist: Option<Playlist>)`, opened from the playlist page and by the command "New smart playlist".

## Tests first

- `sentence_rules`: "Genre is Jazz", "Last played not within 90 days". Only fitting operators are offered.
- `live_preview` with count, 250 ms after the last change.
- `edit_existing` starts from `Playlist.rules`.
- `not_analysed_yet`: BPM and key rules say how many songs are known so far.

## Build

- Three templates to start from: Unplayed gems, Fresh this month, Five stars.

## Verify

```sh
cargo test -p au-ui-library --locked --test smart
```

## Done when

- Works with `FakeEngine`.

+++
id = "UIX-15"
title = "Mixes, statistics, bookmarks, recent"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-12", "UIX-20"]
resources = [
  "ui/au-ui-library/src/mixes/",
  "ui/au-ui-library/src/stats/",
  "ui/au-ui-library/src/recent/",
  "ui/au-ui-library/i18n/en/discover.ftl",
  "ui/au-ui-library/tests/discover.rs",
  "ui/au-ui-library/tests/shots/discover/",
  "ui/au-ui-player/src/bookmarks/",
  "ui/au-ui-player/i18n/en/bookmarks.ftl",
  "ui/au-ui-player/tests/bookmarks.rs",
]
requirements = ["R-SMT-02", "R-STA-01", "R-BKM-01"]
+++

# UIX-15 · Mixes, statistics, bookmarks, recent

**Goal:** Every small tile of the lobby opens a page worth visiting.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md)

## Interfaces

Views for `Mixes`, `Stats`, `Recent`, `Bookmarks`.

## Tests first

- `mix_cards_say_why`: "Because you like …"; one press plays.
- `stats_ranges`: week, month, year, all; top songs, artists, albums, total time, streak, discovered.
- `heat_map_by_day_and_hour` with a text alternative.
- `share_picture_contains_no_server_names`.
- `recent_has_three_parts`: added, played, on this day.
- `bookmark_list_and_edit`: jump, rename, note, delete with undo; also from another song.
- `empty_states` on the first day.

## Build

- Your year in music stays on your own machine; the page says so.
- Charts take their colours from the theme.

## Verify

```sh
cargo test -p au-ui-library --locked --test discover
cargo test -p au-ui-player --locked --test bookmarks
```

## Done when

- Works with `FakeEngine`.

+++
id = "AND-17"
title = "Android mixes, statistics, bookmarks, recent"
milestone = "M4"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["AND-03"]
resources = ["android/feature-discover/"]
requirements = ["R-SMT-02", "R-STA-01", "R-BKM-01"]
+++

# AND-17 · Android mixes, statistics, bookmarks, recent

**Goal:** The lobby's small tiles lead somewhere on the phone too.

**Read:** [app](../design/app.md), [04-engine](../contracts/04-engine.md), [language](../design/language.md)

## Interfaces

Screens for Mixes, Stats, Bookmarks, Recent.

## Tests first

- One test per screen: query in, content shown, main action sends the right intent.
- `bookmark_from_the_player` by holding the seek bar.
- `stats_share_picture_contains_no_server_names`.
- `empty_states`.

## Build

- Charts with Compose drawing, no chart library.

## Verify

```sh
cd android && ./gradlew :feature-discover:testDebugUnitTest
```

## Done when

- Works with `FakeCore`.

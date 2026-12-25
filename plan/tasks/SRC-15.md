+++
id = "SRC-15"
title = "Finding missing covers"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["SRC-11", "SRC-01", "LIB-02", "LIB-06", "ENG-07"]
resources = [
  "crates/au-net/src/cover_search/",
  "crates/au-net/tests/cover_search.rs",
  "crates/au-store/migrations/0006_found_covers.sql",
  "crates/au-store/src/media/found.rs",
  "crates/au-store/tests/found_covers.rs",
  "crates/au-engine/src/handlers/covers/",
  "crates/au-engine/src/query/covers.rs",
  "crates/au-engine/tests/cover_search.rs",
]
requirements = ["R-LIB-02"]
+++

# SRC-15 · Finding missing covers

**Goal:** An album without a cover gets one from the internet by itself, and the link is kept in the database.

**Read:** [05-store](../contracts/05-store.md), [04-engine](../contracts/04-engine.md), ADR-65

## Interfaces

- `au_net::cover_search::CoverSearch::find(&Wanted { artist, album, title, year, mbid }) -> Result<Option<Found { url, service }>, CoreError>`.
- `MediaRepo::{albums_without_cover, found_cover, save_found_cover, forget_found_cover}`. A found cover is a row of `covers` without a source, its `cover_key` is the https link.
- Setting `covers.online`, on by default, beside `lyrics.online`; `privacy.offline_only` wins.

## Tests first

- `takes_the_right_album`: from recorded answers of each service; another artist's album with the same name, a karaoke or tribute album and a year off by more than one are refused. Japanese and accented names match after folding.
- `services_in_order`: Cover Art Archive by MusicBrainz id, then iTunes, then Deezer; the first good answer ends the search.
- `link_is_saved_and_shown`: the album, its songs and its artist's page show the cover; it is in the cache like any other.
- `own_cover_wins`: a cover from a source replaces the found one, also when it arrives later with a scan. A rescan without a cover keeps the found one.
- `asked_once`: not found is remembered for 30 days; offline, a timeout and 5xx are not "not found".
- `off_means_no_request`: with `covers.online` off, or offline only.
- `polite`: one request per second and host; one album at a time, never while a song is loading.
- `dead_link_searches_again`: a saved link that answers 404 is forgotten and looked up once more.

## Build

- Start 5 s after the app and after each finished scan. Albums that are playing come first, then the newest.
- Only artist, album, title and year leave the app. No names of files, no address, no account.
- At least 500 px, square within 10 %.

## Verify

```sh
cargo test -p au-net --locked --test cover_search
cargo test -p au-store --locked --test found_covers
cargo test -p au-engine --locked --test cover_search
```

## Done when

- The owner's songs without a cover have one after a minute.

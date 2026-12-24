+++
id = "UIX-22"
title = "Lyrics view"
milestone = "M3"
size = "L"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-02", "LYR-01", "UIX-07"]
resources = [
  "ui/au-ui-player/src/lyrics/",
  "ui/au-ui-player/i18n/en/lyrics.ftl",
  "ui/au-ui-player/tests/lyrics.rs",
  "ui/au-ui-player/tests/shots/lyrics/",
]
requirements = ["R-LYR-02", "R-LYR-03", "R-LYR-04", "R-LYR-05"]
+++

# UIX-22 · Lyrics view

**Goal:** Lyrics that breathe with the song.

**Read:** [app](../design/app.md), [language](../design/language.md), [08-lyrics](../contracts/08-lyrics.md), [10-ui](../contracts/10-ui.md)

## Interfaces

View for `Lyrics`, usable as a page and inside Now Playing.

## Tests first

- `active_line_and_word_match_timing` at 40 checked moments of a fixture.
- `click_seeks_to_line`.
- `manual_scroll_pauses_following` for 4 s, then "Back to now".
- `layers_can_be_switched`, and furigana sits over the right characters.
- `second_voice_and_background`.
- `resize_keeps_the_active_line_in_place`.
- `unsynced_is_a_quiet_page`; `not_found_offers_search_and_paste` through `LyricsIntent::Search` and `SetText`.
- `reduced_motion`: no blur, no spring.
- Pictures: Japanese with all layers, word sync in the middle of a word, long English lines.

## Build

- Position from the slice plus the clock, drawn every frame while visible and playing. Each line is a `sung_line` from the kit.
- GPUI cannot blur text. Draw inactive lines once into small bitmaps at two blur strengths and reuse them; measure, and fall back to fading when over budget.
- Do not use `@applemusic-like-lyrics` code or shaders (AGPL).

## Verify

```sh
cargo test -p au-ui-player --locked --test lyrics
```

## Done when

- Under 4 ms CPU per frame on the owner's PC with word sync and all layers.

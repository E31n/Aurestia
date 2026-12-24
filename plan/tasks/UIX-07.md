+++
id = "UIX-07"
title = "UI kit: the sung line"
milestone = "M3"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-01", "LYR-01"]
resources = ["ui/au-ui-kit/src/sung_line/", "ui/au-ui-kit/tests/sung_line.rs", "ui/au-ui-kit/tests/shots/sung_line/"]
requirements = ["R-LYR-03"]
+++

# UIX-07 · UI kit: the sung line

**Goal:** One line of lyrics that fills word by word, for the lyrics page and for widgets people build.

**Read:** [08-lyrics](../contracts/08-lyrics.md), [10-ui](../contracts/10-ui.md), [language](../design/language.md)

## Interfaces

`sung_line(line: &LyricLine, now: Cursor, look: &SungLook) -> AnyElement` with `SungLook { size, active, idle, reading, romanized, translation, max_lines }`. The `Cursor` comes from `au_lyrics::Timing`.

## Tests first

- `word_fills_as_it_is_sung` at 20 checked moments, also for right-to-left text.
- `line_without_words_lights_up_as_a_whole`.
- `reading_sits_over_the_right_characters`; romanisation and translation below, each switchable.
- `long_line_wraps_between_words`, and the fill follows the wrap.
- `reduced_motion`: words change colour at once.
- Pictures: Japanese with readings, English in the middle of a word.

## Build

- No state and no clock of its own: same input, same picture.

## Verify

```sh
cargo test -p au-ui-kit --locked --test sung_line
```

## Done when

- One line costs under 0.3 ms in release.

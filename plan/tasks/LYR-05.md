+++
id = "LYR-05"
title = "Chinese and Korean readings"
milestone = "M3"
size = "S"
role = "secondary"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = [
  "crates/au-lyrics/src/zh/",
  "crates/au-lyrics/src/ko/",
  "crates/au-lyrics/src/detect/",
  "crates/au-lyrics/tests/zh_ko.rs",
]
requirements = ["R-LYR-04"]
+++

# LYR-05 · Chinese and Korean readings

**Goal:** Pinyin and romanised Korean, chosen by the right language.

**Read:** [08-lyrics](../contracts/08-lyrics.md)

## Interfaces

`pinyin(line) -> String`, `romaja(line) -> String`, `detect(doc: &LyricsDoc) -> Vec<Lang>` per line.

## Tests first

- `pinyin_with_tones` and `common_two_readings`: 银行 yínháng, 行走 xíngzǒu, 音乐 yīnyuè, 快乐 kuàilè.
- `romaja_sound_changes`: 독립 "dongnip", 같이 "gachi", 신라 "silla".
- `han_only_line_follows_the_song`: in a Japanese song it is Japanese, in a Chinese song Chinese.

## Build

- Phrase list for common characters with two readings, at least 200 entries.

## Verify

```sh
cargo test -p au-lyrics --locked --test zh_ko
```

## Done when

- All pairs pass.

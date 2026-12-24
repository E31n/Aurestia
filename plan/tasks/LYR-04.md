+++
id = "LYR-04"
title = "Japanese readings"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-lyrics/src/ja/", "crates/au-lyrics/tests/ja.rs"]
requirements = ["R-LYR-04", "R-LIB-06"]
+++

# LYR-04 · Japanese readings

**Goal:** Furigana over kanji and natural romaji below, also for search.

**Read:** [08-lyrics](../contracts/08-lyrics.md), [05-store](../contracts/05-store.md)

## Interfaces

`Japanese::load(dict: DictSource) -> Result<Self, CoreError>`, `ruby(&self, line) -> Vec<Ruby>`, `romaji(&self, line) -> String`, `reading_for_search(&self, text) -> String`. `compose` connects the last one to `Hooks.reading`; tracks scanned earlier are indexed again in the background.

## Tests first

- `ruby_only_over_kanji`: 食べる gives "た" over 食 only; 今日 gives きょう over both.
- `romaji_particles`: は as "wa", へ as "e", を as "o"; long vowels as in "tōkyō" for display and "tokyo" for search.
- `katakana_and_small_tsu`: ロック → "rokku", マッチ → "matchi".
- `mixed_line_keeps_latin`.
- `search_reading`: 夜に駆ける → "yoru ni kakeru".

## Build

- `lindera` with IPADIC behind the feature `ja`. sympHH's `romanize.rs` solves the same problem and may be ported with its notice.
- Desktop embeds the dictionary. Android and web fetch the same file on first need (`Service::Assets`) and check its checksum.

## Verify

```sh
cargo test -p au-lyrics --locked --features ja --test ja
```

## Done when

- 60 lines process in under 30 ms in release after loading.

+++
id = "LYR-01"
title = "LRC lyrics and the timing index"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = [
  "crates/au-lyrics/src/lrc/",
  "crates/au-lyrics/src/timing/",
  "crates/au-lyrics/tests/lrc.rs",
  "crates/au-lyrics/tests/timing.rs",
]
requirements = ["R-LYR-02", "R-LYR-03"]
+++

# LYR-01 · LRC lyrics and the timing index

**Goal:** Read every kind of LRC found in the wild, and answer "which word is being sung now" in no time.

**Read:** [08-lyrics](../contracts/08-lyrics.md)

## Interfaces

```rust
pub fn parse_lrc(body: &str) -> LyricsDoc;                       // plain, simple and enhanced LRC
pub struct Timing; impl Timing { pub fn new(doc: Arc<LyricsDoc>, offset_ms: i32) -> Self; pub fn at(&self, ms: u32) -> Cursor; pub fn next_change(&self, ms: u32) -> Option<u32>; }
```

## Tests first

- `simple_and_repeated_stamps`: `[00:10.00][01:10.00]la la` gives two lines.
- `enhanced_words`: `[00:10.00]<00:10.00>Hel<00:10.40>lo <00:10.90>you` gives three words with right byte ranges.
- `messy_files`: `[0:1.5]`, `[00:01:50]`, comma decimals, BOM, CRLF, missing order, `[offset:-200]`, empty lines as pauses.
- `not_lrc_is_plain`: text without stamps has `SyncLevel::None`.
- `translation_pairs`: two lines with the same stamp in different scripts become text plus translation.
- `cursor_is_monotone`: a property test over random docs; `at` never goes back as time goes on, and `next_change` is never skipped.

## Build

- Positive `offset` means the lyrics appear earlier, as most players treat it.
- `at` is a binary search; no allocation.

## Verify

```sh
cargo test -p au-lyrics --locked --test lrc --test timing
```

## Done when

- `at` takes under 1 µs on a 200-line doc in release.

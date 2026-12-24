+++
id = "LYR-02"
title = "TTML, lyricsfile and server lyrics"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = [
  "crates/au-lyrics/src/ttml/",
  "crates/au-lyrics/src/lyricsfile/",
  "crates/au-lyrics/src/structured/",
  "crates/au-lyrics/tests/formats.rs",
]
requirements = ["R-LYR-01", "R-LYR-03"]
+++

# LYR-02 · TTML, lyricsfile and server lyrics

**Goal:** Word-synced lyrics from every source look the same inside.

**Read:** [08-lyrics](../contracts/08-lyrics.md), [02-provider](../contracts/02-provider.md)

## Interfaces

`parse_ttml(&str)`, `parse_lyricsfile(&str)`, `from_structured(&[RawLyrics])`, all returning `Result<LyricsDoc, CoreError>`.

## Tests first

- `ttml_words_voices_background`: agents map to `Main` and `Second`, `x-bg` spans to `Background`, `x-translation` and `x-roman` to their layers.
- `ttml_split_syllables_have_no_space`: "won" + "der" + "ful" stays one word visually, three timed parts.
- `lyricsfile_v1`: the documented YAML gives lines and words; an unknown version falls back to `syncedLyrics`.
- `structured_layers_are_joined` by line index and by time when counts differ.
- `inclusive_offsets_and_multibyte`: Japanese text with OpenSubsonic offsets.
- `xml_bombs_fail_fast`.

## Build

- `quick-xml` without entity expansion. For YAML use a small, maintained parser `[verify]`; the format subset is simple enough to parse by hand if none fits.

## Verify

```sh
cargo test -p au-lyrics --locked --test formats
```

## Done when

- All fixtures parse to the same `LyricsDoc` whatever format they came in.

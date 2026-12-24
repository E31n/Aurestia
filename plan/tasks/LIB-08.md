+++
id = "LIB-08"
title = "Match keys and duplicate rules"
milestone = "M1"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-04"]
resources = [
  "crates/au-library/src/matching/",
  "crates/au-library/tests/matching.rs",
  "crates/au-library/tests/golden/matching.json",
]
requirements = ["R-LIB-05", "R-LIB-03"]
+++

# LIB-08 · Match keys and duplicate rules

**Goal:** Decide reliably when two files are the same song, and never join two different ones.

**Read:** [05-store](../contracts/05-store.md), [01-core](../contracts/01-core.md)

## Interfaces

```rust
pub fn key_track(source: SourceId, t: &RemoteTrack, readings: Option<&dyn Readings>) -> KeyedTrack;      // both types from au_contracts::library
pub fn normalize_title(s: &str) -> NormalTitle;       // { base: String, qualifiers: BTreeSet<Qualifier> }
pub enum Qualifier { Live, Remix(String), Acoustic, Instrumental, Demo, Edit, Cover, Karaoke, Version(String) }
pub fn match_key(t: &Track) -> MatchKey;              // for other devices
```

## Tests first

`matching.json` holds at least 80 labelled pairs. The important ones:
- `live_never_merges_with_studio`: "Song" and "Song (Live at Wembley)" differ. Same for remix, acoustic, instrumental, demo.
- `cosmetic_suffixes_merge`: "Song", "Song - Remastered 2011", "Song (2011 Remaster)", "Song [Explicit]", "Song (feat. X)" are equal.
- `artist_spelling_merges`: "Beyoncé"/"Beyonce", "AC/DC"/"ACDC", "Simon & Garfunkel"/"Simon and Garfunkel", "The Beatles"/"Beatles".
- `wide_and_narrow_text`: "ＡＢＣ" equals "ABC", half-width kana equals full-width.
- `title_that_is_only_a_qualifier`: a song called "Live" or "(Remix)" keeps its title.
- `a_key_has_no_hash`: "Song #1" and "C#" differ from "Song 2" and "C", but no key contains `#`; the store marks split songs with it.
- `unlabelled_discs_stay_apart`: "Track 01" without an artist, or with a stand-in like "Unknown Artist", "[Unknown Artist]" or "<unknown>", in two folders gives two keys. FLAC and MP3 of it in one folder give the same. Item `42` of two servers without folders gives two.
- `featured_artist_moves_to_artists`: "A feat. B" and artists ["A", "B"] give the same key.

## Build

- Unicode NFKC, case folding, remove diacritics and punctuation, collapse spaces.
- Track key = base title + sorted qualifiers + first artist. Duration is compared by the store, not hashed.
- Without an artist the source and the item's folder take its place, or the source and the item itself where there are no folders. Else the first tracks of two unlabelled discs would be one song.
- Never drop a bracket you do not recognise: it becomes `Version(text)`, which keeps tracks apart. A wrong split is a small annoyance, a wrong merge loses a song.
- `reading` is empty without `readings`. The engine passes in what LYR-04 provides.

## Verify

```sh
cargo test -p au-library --locked --test matching
```

## Done when

- All labelled pairs pass, and property tests show that normalising twice changes nothing: `normalize_title(&x.base).base == x.base`, and the key of a key's own title stays the same.

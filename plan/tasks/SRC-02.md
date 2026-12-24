+++
id = "SRC-02"
title = "Reading tags, covers and sidecar files"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = [
  "crates/au-meta/src/read/",
  "crates/au-meta/src/cover/",
  "crates/au-meta/src/sidecar/",
  "crates/au-meta/tests/read.rs",
  "crates/au-meta/tests/fixtures/",
]
requirements = ["R-LIB-01", "R-LYR-01"]
+++

# SRC-02 · Reading tags, covers and sidecar files

**Goal:** Get everything useful out of a music file, however badly it is tagged.

**Read:** [02-provider](../contracts/02-provider.md), [08-lyrics](../contracts/08-lyrics.md)

## Interfaces

```rust
pub fn read_file(path: &Path) -> Result<FileMeta, CoreError>;     // FileMeta { track: RemoteTrack, embedded_cover: bool, embedded_lyrics: Vec<RawLyrics> }
pub fn read(src: &mut dyn ReadSeek, name: &str) -> Result<FileMeta, CoreError>;   // the same without a file system, for the browser
pub fn read_cover(path: &Path) -> Result<Option<CoverImage>, CoreError>;   // embedded, else cover/folder/front.* in the folder
pub fn find_sidecars(path: &Path) -> Vec<RawLyrics>;               // same name: .ttml, .lrc, .txt
pub fn mark_compilations(folder: &mut [RemoteTrack]);              // all songs of one folder
```

## Tests first

- `reads_all_formats`: FLAC, MP3, M4A, Opus, Ogg, WAV, AIFF fixtures return title, artists, album, numbers, year, duration, format.
- `broken_tags_fall_back_to_filename`: `03 - Artist - Title.mp3` without tags gives track 3, artist and title. `noise.mp3` gives the title "noise".
- `old_encodings`: ID3v1 tags in Shift-JIS and Windows-1251 come out readable.
- `several_artists`: `ARTISTS`, `A; B`, `A / B` and repeated fields split; "AC/DC" and "Earth, Wind & Fire" do not.
- `replaygain_and_r128`: `REPLAYGAIN_*` text and Opus `R128_*` numbers give the same decibel values.
- `compilation_detection`: no album artist and 3 or more track artists on one album in one folder means compilation. A tag that says so wins either way.
- `corrupt_file_is_an_error_not_a_panic`: truncated and random files, 200 fuzz inputs.

## Build

- `lofty` 0.26. Split artists only on `;`, ` / ` with spaces, and NUL; keep a short list of names that contain separators.
- Guess the old encoding only when the bytes are not valid UTF-8.
- MusicBrainz ids, compilation flag, `iTunSMPB` and gapless fields are kept.

## Verify

```sh
cargo test -p au-meta --locked --test read
```

## Done when

- Reading 1 000 fixture copies takes under 3 s on the owner's PC in release.

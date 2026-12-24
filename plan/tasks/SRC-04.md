+++
id = "SRC-04"
title = "Writing tags into downloads"
milestone = "M2"
size = "S"
role = "secondary"
review = "standard"
gate = "none"
depends = ["SRC-02"]
resources = ["crates/au-meta/src/write/", "crates/au-meta/tests/write.rs"]
requirements = ["R-OFF-03"]
+++

# SRC-04 · Writing tags into downloads

**Goal:** A downloaded file is complete on its own, in any other player.

**Read:** [02-provider](../contracts/02-provider.md), [08-lyrics](../contracts/08-lyrics.md)

## Interfaces

`write_tags(path, &RemoteTrack, cover: Option<&[u8]>, lyrics: &[RawLyrics]) -> Result<(), CoreError>`.

## Tests first

- `write_then_read_is_equal` for FLAC, MP3, M4A, Opus and Ogg.
- `audio_is_untouched`: decoded samples are identical before and after.
- `synced_lyrics_kept`: LRC goes into the field players read; a TTML goes beside the file.
- `power_cut_is_safe`: work on a copy, then rename.

## Build

- Cover at most 1200 px JPEG. Never write into files from a local source, only our own downloads.

## Verify

```sh
cargo test -p au-meta --locked --test write
```

## Done when

- All five formats pass.

+++
id = "AUD-06"
title = "Short sounds over the music"
milestone = "M3"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["AUD-03"]
resources = ["crates/au-audio/src/short/", "crates/au-audio/tests/short.rs"]
requirements = ["R-HOM-11"]
+++

# AUD-06 · Short sounds over the music

**Goal:** A skin can click and a character can speak, and the music does not notice.

**Read:** [03-audio](../contracts/03-audio.md), [06-home](../contracts/06-home.md)

## Interfaces

`ShortSounds` behind `AudioBackend::sound(path, volume)`, with a path of `Files`; replaces the stub that AUD-03 calls at the end of the chain, before the limiter.

## Tests first

- `starts_within_30_ms`, also while the music is paused or nothing was ever played.
- `music_stays_the_same`: position, `Advanced` and the tap know nothing of it; with both at full level the limiter holds.
- `eight_at_once`, the ninth replaces the oldest. The same one again starts over.
- `bad_file_is_silence`: missing, broken, longer than 10 s or bigger than 2 MiB.
- `follows_volume_and_mute` of the app.

## Build

- Decode once and keep the last 16 in memory. WAV, Ogg, Opus, MP3 through the decoder of AUD-01.

## Verify

```sh
cargo test -p au-audio --locked --test short
```

## Done when

- Works on Windows, and the shared part builds for the browser. AUD-05 connects it there.

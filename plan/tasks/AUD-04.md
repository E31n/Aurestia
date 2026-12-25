+++
id = "AUD-04"
title = "Streaming with instant seeking"
milestone = "M2"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["AUD-03", "SRC-01"]
resources = ["crates/au-audio/src/bytes/", "crates/au-audio/tests/bytes.rs"]
requirements = ["R-PLY-02"]
+++

# AUD-04 · Streaming with instant seeking

**Goal:** Server music starts fast, seeks anywhere at once, and survives a bad connection.

**Read:** [03-audio](../contracts/03-audio.md), [02-provider](../contracts/02-provider.md), [quality](../quality.md)

## Interfaces

`Streams::new(net: Arc<Net>, spill: PathBuf)`, a `ByteOpener` for `Http` (and `File`, through `Files`). Its `ByteSource` never waits: `ErrorKind::WouldBlock` for bytes that have not arrived, `io::Error::other(CoreError)` for its own errors. `Opened::arrived` tells how much is there. The pipeline (AUD-03) does the rest.

## Tests first

With `FixtureServer` at 2 Mbit/s and 80 ms delay:
- `starts_before_the_download_ends`: a 40 MB FLAC plays within 700 ms.
- `seek_to_90_percent`: sound within 500 ms plus one round trip, using a second range request.
- `seek_back_is_local`: already loaded parts cause no request.
- `buffered_parts_are_told`: after a jump to 90 %, `Buffered` names two spans.
- `stall_then_resume`: the server is silent for 8 s; playback uses the buffer, reports `Waiting`, and continues at the right sample.
- `server_without_ranges`: plays; seeking forward waits for the data and says so.
- `finished_file_is_offered`: once every byte is there, `AudioEvent::Stored` names a file identical to the original.
- `expired_address_fails_clearly`: after `expires_at`, a refused request is a `Failed` at once that keeps the position. ENG-05 resolves the song anew and loads it there.

## Build

- Read ahead 30 s. When paused for more than 60 s, stop reading and close the connection; reopen on play.
- Store loaded ranges in a sparse temporary file, in memory on the web.
- First request: the start and, for MP4 and Ogg, the last 64 KiB, because their index and length are read when the file is opened. The table of an MP3 needs the whole file (ADR-45): give such a stream out as live until every byte is there, or make the table from what has arrived.

## Verify

```sh
cargo test -p au-audio --locked --test bytes
```

## Done when

- AUD-03's pipeline tests also pass with a streamed source.

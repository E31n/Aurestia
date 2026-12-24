+++
id = "CON-05"
title = "Casting: outputs, file server, DLNA"
milestone = "M6"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-04"]
resources = [
  "crates/au-cast/src/switch/",
  "crates/au-cast/src/serve/",
  "crates/au-cast/src/dlna/",
  "crates/au-cast/tests/switch.rs",
  "crates/au-cast/tests/dlna.rs",
]
requirements = ["R-CON-01"]
+++

# CON-05 · Casting: outputs, file server, DLNA

**Goal:** The living-room receiver is one more entry in the list of outputs.

**Read:** [03-audio](../contracts/03-audio.md), [02-provider](../contracts/02-provider.md), [decisions](../decisions.md)

## Interfaces

```rust
pub struct CastSwitch; impl CastSwitch { pub fn new(local: Arc<dyn AudioBackend>, finders: Vec<Arc<dyn CastFinder>>, rt: Arc<dyn Runtime>) -> Arc<dyn AudioBackend>; }
pub trait CastFinder: MaybeSend + MaybeSync { fn devices(&self) -> watch::Receiver<Vec<OutputDevice>>; fn open(&self, key: &str) -> Result<Arc<dyn AudioBackend>, CoreError>; }
```
`dlna::Finder`, and `serve/`: a small HTTP server that offers the current song to the device.

## Tests first

- `switch_lists_local_and_cast_outputs` together.
- `switching_keeps_song_and_position`: to the device and back, within 1 s; the old output stops first.
- `device_disappears`: `OutputLost`, and nothing starts on the loudspeakers.
- With a fake renderer: `discover_play_seek_volume_stop`, `gapless_when_supported` through the next-URI call.
- `unplayable_formats_are_converted` to WAV or MP3.
- `served_links_are_secret_and_short_lived`, on the local network only.

## Build

- `CastSwitch` implements `AudioBackend`, so the engine does not know about casting (ADR-20).
- `rupnp`. Poll the position once a second; use events when offered.

## Verify

```sh
cargo test -p au-cast --locked --test switch --test dlna
```

## Done when

- Checked with one real device, named in the summary, or marked unconfirmed.

# Architecture

```text
 Desktop (Win/Linux/macOS)      Browser                      Android
 apps/desktop                   apps/web (WASM)              android/ (Compose)
        └──────── ui/au-ui-* (GPUI) ────────┘                    │
                          │ EngineApi                       au-ffi (UniFFI)
                          └───────────────┬──────────────────────┘
                                     au-engine
   ┌───────────┬──────────┬───────────┬───┴──────┬───────────┬───────────┬──────────┐
 au-library  au-queue  au-lyrics   au-theme   au-home    au-widgets  au-scrobble au-connect
   │                                                                                  │
 au-store ── au-net ── au-provider-{local,subsonic,jellyfin,http} ── au-meta      apps/relay
   │
 au-audio ── au-dsp ── au-analysis      au-platform (media keys, secrets, network)
```

## Crates

| Crate | Owns | May depend on |
|---|---|---|
| `au-contracts` | Types and traits only | nothing in the workspace |
| `au-testkit` | Fakes, fixtures, generators (dev-dependency only) | `au-contracts` |
| `au-store` | SQLite, migrations, repositories, search | `au-contracts` |
| `au-net` | HTTP client, retries, image cache, art links | `au-contracts`, `au-store` |
| `au-meta` | Reading and writing tags, covers, sidecars | `au-contracts` |
| `au-provider-*` | One source kind each | `au-contracts`, `au-net`, `au-meta` (local only) |
| `au-library` | Matching, ingest, sync, playlists, downloads, smart lists, mixes | `au-contracts`, `au-store`, `au-net`, `au-meta`. Development dependencies include `au-dsp` (allocator benchmark) |
| `au-queue` | Queue order, shuffle, contexts. Pure logic | `au-contracts` |
| `au-dsp` | Signal processing. Pure, no I/O | `au-contracts` |
| `au-audio` | Decoding, pipeline, output, `AudioBackend` for desktop and web | `au-contracts`, `au-dsp`, `au-net` |
| `au-analysis` | Vibe features, BPM, key, loudness, automix plans | `au-contracts`, `au-dsp`, `au-audio` (decoder), `au-store` |
| `au-lyrics` | Parsing, lookup, readings, translation | `au-contracts`, `au-net`, `au-store` |
| `au-theme` | Palette, tokens, skins | `au-contracts` |
| `au-home` | Lobby document, layout, presets, packs | `au-contracts` |
| `au-script` | The sandbox: strangers' scripts for plugins and widgets | nothing in the workspace |
| `au-widgets` | Widgets: app data and actions, blocks, scripts, installing | `au-contracts`, `au-net`, `au-script` |
| `au-scrobble` | ListenBrainz, Last.fm, server reports | `au-contracts`, `au-net`, `au-store` |
| `au-connect`, `au-cast` | Handoff, rooms; DLNA, Chromecast | `au-contracts`, `au-net` |
| `au-platform` | OS and browser adapters | `au-contracts` |
| `au-engine` | Wires everything, handles intents, publishes slices | everything above |
| `au-bridge` | Carries `EngineApi` across a border as messages | `au-contracts` |
| `au-ffi` | UniFFI surface | `au-contracts`, `au-engine`, `au-platform`; for what Kotlin draws: `au-dsp`, `au-home`, `au-lyrics`, `au-theme` |
| `ui/au-ui-kit` | Tokens, controls, covers, lists, motion, strings, visualiser styles, the sung line | `au-contracts`, `gpui-kit`, `au-dsp` (spectrum), `au-theme` (colours of covers), `au-lyrics` without its default features (timing) |
| `ui/au-ui-library`, `ui/au-ui-shell` | Screens | `au-ui-kit`, `au-contracts` |
| `ui/au-ui-player` | Now Playing, queue, lyrics, visualisers, sound | `au-ui-kit`, `au-contracts`, `au-dsp` (EQ curve), `au-lyrics` without its default features (timing) |
| `ui/au-ui-home` | Lobby, widget builder | `au-ui-kit`, `au-contracts`, `au-home`, `au-theme` (skins), `au-lyrics` without its default features (timing) |
| `ui/au-ui-a11y` | Accessibility audit, tests only | every `ui/` crate, `au-testkit` |
| `apps/{desktop,web,relay,ctl}` | Thin binaries `aurestia-desktop`, `aurestia-web`, `aurestia-relay`, `aurestia-ctl` | anything |

- UI crates never depend on `au-engine`, only on `EngineApi`. They are built and tested against `FakeEngine`.
- `au-lyrics` keeps everything that needs the network or the store behind its default feature `finder`, so screens can use the timing code alone.
- Wiring inside the engine is one table: [04-engine](contracts/04-engine.md#inside-au-engine). Wiring of screens is the registry: [10-ui](contracts/10-ui.md).
- Sideways dependencies between `ui/au-ui-*` screens are forbidden. `tools/ci/check_layers.py` (FND-05) enforces this table.

## Threads

| Platform | UI | Engine and store | Audio |
|---|---|---|---|
| Desktop | GPUI main thread | tokio runtime (4 workers), 1 SQLite writer, 4 readers | cpal callback + 1 decode thread |
| Browser | GPUI on the page | One worker: engine, network, SQLite on OPFS. It exchanges messages with the page (ADR-27) | A second worker decodes and mixes (ADR-60) and feeds an audio worklet directly |
| Android | Compose main thread | tokio runtime inside the core | Media3 threads |

- The audio callback never locks, allocates or logs.
- Visualisers read `PcmTap` directly each frame. Audio data never goes through slices.

## A tap on "play"

1. UI dispatches `Queue::Play { what, start }`.
2. The engine expands the target to track ids, builds the queue, saves it, publishes `QueueSlice`.
3. The policy picks a version (local first, then best quality for the network) and asks its provider to `resolve` a stream.
4. `AudioBackend::load`, then `preload_next` for the following track.
5. `AudioEvent`s update `PlaybackSlice`. `Advanced` moves the queue without a gap.
6. Media keys, lyrics and theme react to the same slices. History and scrobbling react to the events `PlayStarted` and `PlayEnded`, because a slice may skip a value.

## Failure rules

- A source going offline marks its tracks unavailable. It never deletes them.
- A track that cannot play: try its next version, then skip with a notice. After 3 failures in a row, stop.
- Every write to a server goes through the outbox, so it survives being offline and restarts.
- Corrupt database: move it aside, rebuild from the sources, keep likes, plays and playlists by restoring the last good backup (daily, 3 kept).

# Architecture

[Overview](../README.md) · [Feature guide](FEATURES.md) · [Builds](RELEASING.md)

Aurestia keeps library identity, playback decisions and persistence in Rust. Each client owns its rendering, input and platform lifecycle. A view sends an intent to change something, submits a query for data it needs once, and watches state slices for changes. This keeps a progress update from requiring a new library snapshot.

```mermaid
flowchart TB
    D[Desktop · GPUI] --> C
    W[Browser · GPUI] --> B[Wasm workers] --> C
    A[Android · Compose] --> F[UniFFI · Kotlin] --> C
    C[au-contracts · intents, queries, slices] <--> E[au-engine]
    E --> L[Library · queue · playlists]
    E --> S[Store · indexes · sync]
    E --> H[Home · themes · widgets]
    E --> P[Local · Subsonic · Jellyfin · HTTP plugins]
    E --> Y[Tags · lyrics · readings]
    E --> R[Audio backend]
    R --> N[Desktop audio and DSP]
    R --> M[Android Media3]
    R --> X[Web audio worker and worklet]
    P -. optional browser proxy .-> T[Self-hosted relay]
```

## Follow a song

1. A user opens a file or selects a row. The client supplies a playback target and starting position. See [desktop composition](../crates/au-engine/src/compose/desktop.rs) for how opened files become library tracks.
2. [Queue handlers](../crates/au-engine/src/handlers/queue) update the order. The library keeps the user-facing song separate from its playable copies so the selected source can resolve its own ID.
3. A [provider](../crates/au-engine/src/compose/providers.rs) resolves the copy to local bytes or an authenticated stream. The network layer applies connection policy. Server credentials belong to the source.
4. [Playback](../crates/au-engine/src/handlers/playback) coordinates the backend and handles position and completion events. The next track, repeat behavior and session state belong to the engine.
5. Subscribers update the player, queue, lyrics, lobby and platform media controls. Cover lookup, downloads and reporting are separate operations with their own policies.

## Where to make a change

| Concern | Starting points |
| --- | --- |
| Shared API and identifiers | [au-contracts](../crates/au-contracts/src), [contract notes](../plan/contracts/README.md) |
| Lifecycle, intents and queries | [Composition](../crates/au-engine/src/compose), [handlers](../crates/au-engine/src/handlers), [queries](../crates/au-engine/src/query) |
| Identity, search and persistence | [au-library](../crates/au-library), [au-store](../crates/au-store), [au-queue](../crates/au-queue) |
| Sources and transport | [Local](../crates/au-provider-local), [OpenSubsonic](../crates/au-provider-subsonic), [Jellyfin](../crates/au-provider-jellyfin), [HTTP](../crates/au-provider-http), [au-net](../crates/au-net) |
| Audio and analysis | [au-audio](../crates/au-audio), [au-dsp](../crates/au-dsp), [au-analysis](../crates/au-analysis) |
| Words and artwork | [au-meta](../crates/au-meta), [au-lyrics](../crates/au-lyrics), [cover handlers](../crates/au-engine/src/handlers/covers) |
| Layout, style and widgets | [au-home](../crates/au-home), [au-theme](../crates/au-theme), [au-widgets](../crates/au-widgets), [presets](../assets/presets) |
| Desktop and web interface | [Shared UI](../ui), [desktop entry](../apps/desktop/src), [web entry](../apps/web/src) |
| Android | [App](../android/app), [Kotlin bridge](../android/core-bridge), [Rust exports](../crates/au-ffi), [playback service](../android/playback) |
| Self-hosting | [Relay](../apps/relay), [deployment](../deploy) |

## Platform boundaries

**Desktop** links the engine directly, persists the library in a profile and renders GPUI views. The Spine renderer holds the active character runtime and schedules work while the lobby is visible. On Windows the current renderer copies prepared GPU pixels back to a GPUI image. This is a known performance cost.

**Android** uses UniFFI bindings generated from the Rust library built by Gradle. A Compose view consumes the bridge, while Media3 owns Android playback. Rust registers the local provider and server factories. App-private imported music and credentials live outside the distributable.

**Web** loads a Wasm module for the page and workers. The audio worker feeds a worklet. Browser storage and network rules differ from native filesystem and socket access. The [relay](../deploy/README.md) is optional infrastructure, with its own access-control requirements.

## Optional assets and trust

The desktop installer reads the catalog supplied with the executable. It checks a requested ZIP's declared size and SHA-256, accepts known filenames, caps expanded data and stages the result before renaming it into the profile. The catalog is the trust anchor. Distribute it with the application. See [installer](../crates/au-engine/src/compose/desktop/packs.rs) and [builder](../tools/optional_packs.py).

The [design plan](../plan/README.md) includes future work. Use the [feature guide](FEATURES.md) and tagged release notes to decide what a particular release supports.

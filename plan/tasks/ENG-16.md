+++
id = "ENG-16"
title = "Bridge between screens and engine"
milestone = "M2"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-bridge/"]
requirements = ["R-Q-01", "R-OS-02"]
+++

# ENG-16 · Bridge between screens and engine

**Goal:** In the browser the engine lives in a worker, and no screen notices.

**Read:** [04-engine](../contracts/04-engine.md), [01-core](../contracts/01-core.md), [architecture](../architecture.md), [spike reports](../spikes/README.md)

## Interfaces

```rust
pub trait Link: MaybeSend + MaybeSync { fn send(&self, message: Vec<u8>); }                 // `postMessage`, or a queue in tests
pub struct ScreenSide; impl ScreenSide { pub fn new(link: Arc<dyn Link>, rt: Arc<dyn Runtime>, tap: Option<Arc<dyn PcmTap>>) -> Arc<Self>; pub fn receive(&self, message: &[u8]); }     // implements EngineApi
pub struct EngineSide; impl EngineSide { pub fn new(engine: Arc<dyn EngineApi>, link: Arc<dyn Link>, rt: Arc<dyn Runtime>) -> Self; pub fn receive(&self, message: &[u8]); }
```

## Tests first

- `no_screen_can_tell`: one list of checks runs against `FakeEngine` directly and through the bridge: order of intents, every slice, frames, notices, requests, a query that answers, one that fails.
- `only_the_newest_value_matters`: 1 000 slice updates while the page is busy become a few messages, and the last one arrives.
- `only_watched_frames_cross`.
- `dropped_query_is_cancelled` on the engine's side.
- `requests_cross_once`: one that arrives when the future was just dropped waits for the next one.
- `secrets_cross_but_stay_out_of_logs`, with logging at its most detailed.
- `nonsense_is_refused`: 10 000 random and cut-off messages end in a logged error, never in a panic.

## Build

- MessagePack with field names (`rmp-serde`); bytes stay bytes. A slice is sent again only after the page has taken the last one.
- Nothing about browsers in here: PLT-06 and APP-02 connect it to `postMessage`.

## Verify

```sh
cargo test -p au-bridge --locked
cargo check -p au-bridge --locked --target wasm32-unknown-unknown
```

## Done when

- The time a real page and worker need for one playback slice, one full widget frame and a page of 500 tracks is in the summary, next to what SPK-02 measured.

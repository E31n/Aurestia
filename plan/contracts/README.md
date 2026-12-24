# Contracts

The names every task builds against. Freezing them is what lets tasks run at the same time.

| Doc | Becomes | Owner task |
|---|---|---|
| [01-core](01-core.md) | `au-contracts::{ids, model, error, rt, platform, json}` | FND-03 |
| [02-provider](02-provider.md) | `au-contracts::provider` | FND-03 |
| [03-audio](03-audio.md) | `au-contracts::audio` | FND-03 |
| [04-engine](04-engine.md) | `au-contracts::engine` | FND-03 |
| [05-store](05-store.md) | `au-store` schema and repositories, `au-contracts::library` | LIB-01 to LIB-06, FND-03 |
| [06-home](06-home.md) | `au-contracts::home`, `au-home` | FND-03, HOM-01 |
| [07-widgets](07-widgets.md) | `au-contracts::widget`, `au-widgets` | FND-03, WGT-02 |
| [08-lyrics](08-lyrics.md) | `au-contracts::lyrics` | FND-03 |
| [09-source-plugin](09-source-plugin.md) | HTTP protocol for external sources | SRC-09 |
| [10-ui](10-ui.md) | `au-contracts::{nav, theme}`, the registry in `au-ui-kit` | FND-03, UIX-01 |

## Rules

- Before FND-03 merges, these docs are the source. After it merges, `crates/au-contracts` is the source and these docs explain it.
- Frozen after FND-03: change a contract only through a `CCR-<n>` task ([orchestration](../orchestration.md#changing-a-contract)).
- Additive changes only: new optional field, new enum variant, new defaulted trait method. Anything else needs the owner.
- Every public enum is `#[non_exhaustive]`. UI code always has a fallback arm.
- Everything that crosses a boundary derives `Clone, Debug, PartialEq, Serialize, Deserialize`. JSON is `camelCase`. Only [`Secret`](01-core.md#platform) refuses to be written, except on purpose. What carries a key but has to travel (stream addresses, header values, invitations, login pages) is `Private`: written like any text, but `***` in a log.
- Boundaries are real: in the browser the engine runs in a worker and talks to the page in messages, on Android it talks to Kotlin. So shared types have named fields and no tuples, no fixed arrays, no `usize`, no references. Bytes are `Vec<u8>` with `serde_bytes`.
- In documents that people share (lobby, skin, a widget's frame) a field that equals its default is left out when writing and gets its default when it is missing. Messages between the engine and the screens carry every field, except inside these documents and in an `Action`, which leaves out empty `args` and missing `grants`.
- A `Result` is `{ "Ok": … }` or `{ "Err": … }`. Flags (`Capabilities`) are their number.
- Enums in JSON: no variant has data → a plain string (`"cover"`). Variants with named fields → `{ "kind": "link", "url": "…" }`. An enum that also has `Variant(value)` → `{ "kind": "tracks", "value": [1, 2] }`, then for all of its variants. Shorter forms exist only where a doc shows them ([06-home](06-home.md#document), [07-widgets](07-widgets.md#blocks)).
- Documents that travel between people and versions (lobby, skin, widget manifest, packs) are read with [`au_contracts::json::read_tolerant`](01-core.md#reading-documents): what an app does not understand is left out and named, the rest is kept. Such a document is never written over, the first change makes a copy. So a new variant needs no new `schema`.
- The short forms are the same in JSON and in MessagePack.
- No I/O, no async runtime and no platform code in `au-contracts`. `tokio` with only its `sync` feature is allowed. It must build for Windows, Linux, macOS, Android and `wasm32-unknown-unknown`.
- `[verify]` marks a third-party detail that must be confirmed against the pinned version before coding against it. Write what you found in your summary; the coordinator updates the doc when merging.

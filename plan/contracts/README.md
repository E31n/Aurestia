# Contracts

The names every task builds against. Freezing them is what lets tasks run at the same time.

| Doc | Becomes | Owner task |
|---|---|---|
| [01-core](01-core.md) | `au-contracts::{ids, model, error, rt, platform}` | FND-03 |
| [02-provider](02-provider.md) | `au-contracts::provider` | FND-03 |
| [03-audio](03-audio.md) | `au-contracts::audio` | FND-03 |
| [04-engine](04-engine.md) | `au-contracts::engine` | FND-03 |
| [05-store](05-store.md) | `au-store` schema and repositories | LIB-01 to LIB-06 |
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
- Everything that crosses a boundary derives `Clone, Debug, PartialEq, Serialize, Deserialize`, except `Secret` and the intents that hold one. JSON is `camelCase`.
- Enums in JSON: no variant has data → a plain string (`"cover"`). Variants with named fields → `{ "kind": "link", "url": "…" }`. An enum that also has `Variant(value)` → `{ "kind": "tracks", "value": [1, 2] }`. Shorter forms exist only where a doc shows them ([06-home](06-home.md#document), [07-widgets](07-widgets.md#blocks)).
- No I/O, no async runtime and no platform code in `au-contracts`. `tokio` with only its `sync` feature is allowed. It must build for Windows, Linux, macOS, Android and `wasm32-unknown-unknown`.
- `[verify]` marks a third-party detail that must be confirmed against the pinned version before coding against it. Write what you found in your summary; the coordinator updates the doc when merging.

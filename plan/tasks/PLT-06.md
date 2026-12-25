+++
id = "PLT-06"
title = "Browser adapters"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["SPK-02", "FND-04"]
resources = ["crates/au-platform/src/web/", "crates/au-platform/tests/web.rs"]
requirements = ["R-OS-02", "R-Q-04"]
+++

# PLT-06 · Browser adapters

**Goal:** Media keys, secrets, files and timing in the browser, behind the same traits.

**Read:** [architecture](../architecture.md), [01-core](../contracts/01-core.md), [04-engine](../contracts/04-engine.md)

## Interfaces

`WebPlatform` (`Platform`, in the worker) with `PageSide`, its part on the page for what only a page can do; `WebRuntime` (`Runtime`, on the page and in the worker), `WebSecrets` (`SecretStore`), `WebFiles` (`Files`, in OPFS), `WebMediaSession`, `WebFolder` (File System Access).

## Tests first

In headless Chrome:
- `runtime_timers_and_cancel`.
- `one_clock`: `mono_ms` on the page and in the worker differ by less than 5 ms.
- `files_survive_a_reload`, and the shared tests of `DiskFiles` pass.
- `page_answers_reach_the_worker`: on the first import the page asks for `navigator.storage.persist()`; a no becomes `StorageMayBeCleared`. Battery comes the same way.
- `secrets_are_encrypted_at_rest`: a key that cannot be exported, stored in IndexedDB; the raw database holds no readable token.
- `media_session_reflects_slice` and its buttons send intents.
- `folder_access_returns_after_reload`: asks again only when the browser demands it.

## Build

- Storage permission, clipboard, fonts and the `AudioContext` stay on the page ([SPK-02](../spikes/SPK-02.md)). Data in the browser can be deleted by it at any time: say so once.
- Chrome may show media controls only when an `<audio>` element plays `[verify]`; if so, loop a silent one.
- Network: `navigator.onLine` and `connection.saveData`.
- Without File System Access (Firefox, Safari), offer picking files, stored in OPFS.

## Verify

```sh
wasm-pack test --headless --chrome crates/au-platform -- --test web
```

## Done when

- Media keys work in Chrome and Firefox.

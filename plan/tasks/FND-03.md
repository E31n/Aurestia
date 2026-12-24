+++
id = "FND-03"
title = "Contracts crate"
milestone = "M0"
size = "L"
role = "coordinator"
review = "deep"
gate = "owner"
depends = ["FND-02"]
resources = ["crates/au-contracts/", "plan/contracts/"]
requirements = ["R-Q-01"]
+++

# FND-03 · Contracts crate

**Goal:** Every shared type and trait exists in code exactly as the contract docs describe it, then freezes.

**Read:** [contracts](../contracts/README.md), [01-core](../contracts/01-core.md), [02-provider](../contracts/02-provider.md), [03-audio](../contracts/03-audio.md), [04-engine](../contracts/04-engine.md), [05-store](../contracts/05-store.md) (the shared types only), [06-home](../contracts/06-home.md), [07-widgets](../contracts/07-widgets.md), [08-lyrics](../contracts/08-lyrics.md), [10-ui](../contracts/10-ui.md)

## Interfaces

- Modules `ids`, `model`, `error`, `json`, `rt`, `platform`, `library`, `provider`, `audio`, `engine`, `home`, `nav`, `widget`, `lyrics`, `theme`, plus `pub const CONTRACT_REV: u32 = 1`.

## Tests first

- `round_trips_every_type`: a `sample()` value of every type that crosses survives JSON and MessagePack and comes out equal. The JSON is committed under `tests/golden/`.
- `the_whole_engine_can_cross`: in the test, a stand-in for `EngineApi` that shares nothing with a small fake engine but a queue of bytes. An intent with a secret arrives, slices and frames follow, a query answers, fails and is cancelled. If this cannot be written, the contract is wrong.
- `traits_move_between_threads`: `Arc<dyn AudioBackend>`, `Arc<dyn EngineApi>` and a scan future go to another thread (native).
- `signal_lobby_parses`: `plan/contracts/golden/signal-lobby.json` parses into `HomeDoc` and serialises back to an equal JSON value. Fields the file leaves out get their defaults.
- `dsp_defaults_match_table`, `format_rank_order`: FLAC 24/96 > FLAC 16/44.1 > Opus 192 > MP3 256 > MP3 128.
- `camelot_codes`: C major `8B`, A minor `8A`, F# major `2B`, D# minor `2A`.
- `every_setting_has_default_and_validator`, and `Ui(name)` accepts any JSON up to 16 KiB.
- `secret_never_leaks`: `format!("{:?}", Secret::new("hunter2"))` contains `***` and not the secret. `serde_json::to_string` of an intent with a secret is an error; inside `crossing` it works, and afterwards it is an error again, also after a panic.
- `unknown_parts_are_left_out`: `read_tolerant` on a lobby with an unknown variant and effect, a number where a text belongs, and a tile without `rect`: everything else is there, and each mistake is named once with its path. An unknown widget or action is kept.

## Build

- Copy the types from the docs. Where a doc is ambiguous, fix the doc in the same branch and list the change in the summary.
- Only types and traits, plus `read_tolerant` and `crossing`. The section "Inside `au-engine`" belongs to ENG-04, `Registry` to UIX-01, `Db` to LIB-01.
- `MaybeSend`/`MaybeSync` blanket implementations; `BoxFut` per target.
- `SettingKey`: variants, dotted names, default values and validators in one table macro.
- No dependency besides `serde`, `serde_json`, `serde_bytes`, `serde_path_to_error`, `thiserror`, `bitflags`, `tokio` (`sync` only). `rmp-serde` for tests.

## Verify

```sh
cargo test -p au-contracts --locked
cargo check -p au-contracts --locked --target wasm32-unknown-unknown
cargo check -p au-contracts --locked --target aarch64-linux-android
```

## Done when

- The owner has approved the public API (`cargo doc -p au-contracts`).
- From here on the crate changes only through `CCR-` tasks.

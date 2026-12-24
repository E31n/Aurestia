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

**Read:** [contracts](../contracts/README.md), [01-core](../contracts/01-core.md), [02-provider](../contracts/02-provider.md), [03-audio](../contracts/03-audio.md), [04-engine](../contracts/04-engine.md), [06-home](../contracts/06-home.md), [07-widgets](../contracts/07-widgets.md), [08-lyrics](../contracts/08-lyrics.md), [10-ui](../contracts/10-ui.md)

## Interfaces

- Modules `ids`, `model`, `error`, `rt`, `platform`, `provider`, `audio`, `engine`, `home`, `nav`, `widget`, `lyrics`, `theme`, plus `pub const CONTRACT_REV: u32 = 1`.

## Tests first

- `round_trips_every_type`: a `sample()` value of every serialisable type survives JSON and comes out equal. JSON is committed under `tests/golden/`.
- `signal_lobby_parses`: `plan/contracts/golden/signal-lobby.json` parses into `HomeDoc` and serialises back to an equal JSON value. Fields the file leaves out get their defaults.
- `dsp_defaults_match_table`, `format_rank_order`: FLAC 24/96 > FLAC 16/44.1 > Opus 192 > MP3 256 > MP3 128.
- `camelot_codes`: C major `8B`, A minor `8A`, F# major `2B`, D# minor `2A`.
- `every_setting_has_default_and_validator`, and `Ui(name)` accepts any JSON up to 16 KiB.
- `secret_never_prints`: `format!("{:?}", Secret::new("hunter2"))` contains `***` and not the secret. A `compile_fail` doc test proves it is not `Serialize`.
- `unknown_variant_is_tolerated`: a `HomeDoc` with an unknown tile variant, action or effect, and a `WidgetFrame` with an unknown block, load with a fallback instead of failing.

## Build

- Copy the types from the docs. Where a doc is ambiguous, fix the doc in the same branch and list the change in the summary.
- Only types and traits. The section "Inside `au-engine`" belongs to ENG-04, `Registry` to UIX-01, `Db` to LIB-01.
- `MaybeSend`/`MaybeSync` blanket implementations; `BoxFut` per target.
- `SettingKey`: variants, dotted names, default values and validators in one table macro.
- No dependency besides `serde`, `serde_json`, `thiserror`, `bitflags`, `tokio` (`sync` only).

## Verify

```sh
cargo test -p au-contracts --locked
cargo check -p au-contracts --locked --target wasm32-unknown-unknown
cargo check -p au-contracts --locked --target aarch64-linux-android
```

## Done when

- The owner has approved the public API (`cargo doc -p au-contracts`).
- From here on the crate changes only through `CCR-` tasks.

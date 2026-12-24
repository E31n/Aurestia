+++
id = "FND-02"
title = "Workspace skeleton with every crate and dependency"
milestone = "M0"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-01"]
resources = ["Cargo.toml", "Cargo.lock", "deny.toml", "clippy.toml", "crates/", "ui/", "apps/", "assets/", "tools/README.md", "tools/enter.ps1", "tools/enter.sh", "tools/tests/enter.test.ps1"]
requirements = ["R-Q-01"]
+++

# FND-02 · Workspace skeleton with every crate and dependency

**Goal:** Every crate, module folder and dependency exists, so no later task has to edit a shared file.

**Read:** [architecture](../architecture.md), [dependencies](../dependencies.md), [contracts](../contracts/README.md)

## Interfaces

- Workspace members `crates/*`, `ui/*`, `apps/*`. `spikes/`, `android/`, `sdk/` and `tools/` are excluded.
- Modules are empty: a `mod.rs` with one doc comment. ENG-04 adds the stubs of the engine, UIX-01 those of the screens.
- Binaries `aurestia-desktop`, `aurestia-web`, `aurestia-relay`, `aurestia-ctl`.
- `apps/desktop` opens an empty GPUI window titled "Aurestia".

## Tests first

- `apps/desktop/tests/smoke.rs`, `draws_without_a_window`: one simple view through the wgpu renderer, as described under "Tests" in [10-ui](../contracts/10-ui.md#tests), gives the same bytes twice.
- Layer rule: no crate depends on something `architecture.md` does not allow. `cargo metadata` output is compared with the table by hand here; FND-05 automates it.

## Build

- `python plan/tools/plan.py paths crates ui apps assets` prints every path the cards own. A folder under `src/` becomes a module with a `mod.rs` holding only a doc comment, and `lib.rs` declares all modules, with the platform or feature they need. Test files and folders for data are not created: Cargo finds them by itself, and 170 empty tests would be 170 programs to link. A `build.rs` is written by its card, without new dependencies.
- All versions live in `[workspace.dependencies]`, exactly as in `dependencies.md`. Each crate lists what its tasks will need, even before use.
- Undecided pairs (Opus, stretch, script engine) are not added. They live in their spikes, which have a `Cargo.toml` of their own; the winner comes in through a `DEP-` task when the report is merged.
- `[workspace.package]`: edition 2024, `rust-version = "1.100"`, `license = "GPL-3.0-only"`, `publish = false`, version 0.1.0.
- Lints: `unsafe_code = "deny"` except `au-ffi`, `au-platform`, `au-dsp` and `au-audio` (device notices of Windows); clippy `all = warn`, `unwrap_used` and `expect_used = warn` outside tests.
- Heavy parts behind cargo features, off in `au-engine` by default: `ja` (lindera; `ja-embedded` with its dictionary), `analysis` (bliss), `cast`. `aurestia-desktop` has `full` for what people get.
- `cargo test --release` stays quick to build. What people install is built with the profile `dist`, the browser app with `web`.
- `au-lyrics` has a default feature `finder` that pulls in `au-net` and `au-store`. The `ui/` crates switch it off.
- `deny.toml`: allow only licences on the dependency list; ban `symphonia-adapter-fdk-aac`.
- Record the size of the target directory after the first full check in `tools/README.md`.
- SQLite for the browser is C code. `tools/enter` finds a `clang` that knows WebAssembly, for example the one of the Android NDK.

## Verify

```sh
cargo check --workspace --all-targets --locked
cargo check --target wasm32-unknown-unknown --locked --workspace --exclude au-cast --exclude au-ffi --exclude aurestia-desktop --exclude aurestia-ctl --exclude aurestia-relay
cargo deny check
```

## Done when

- All three commands pass from a clean clone after `tools/enter`, and `au-contracts` also checks for Android. Whatever must run in the browser is checked for it from the first day.
- A crate that fails for a reason outside this card holds up nobody: take it out of the command here (`--exclude`), name it with the reason in the summary, and it gets a card of its own. `au-contracts` is the one crate that must pass, because FND-03 waits for it.
- `git status` is clean after a build, so nobody's `Cargo.lock` changes by accident.

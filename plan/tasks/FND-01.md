+++
id = "FND-01"
title = "Build environment and repository basics"
milestone = "M0"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = []
resources = [
  "tools/enter.ps1",
  "tools/enter.sh",
  "tools/README.md",
  "tools/tests/",
  "rust-toolchain.toml",
  ".cargo/config.toml",
  ".gitattributes",
  ".editorconfig",
  ".gitignore",
  "rustfmt.toml",
  "LICENSE",
  "NOTICE.md",
  "README.md",
]
requirements = ["R-Q-01"]
+++

# FND-01 · Build environment and repository basics

**Goal:** One command prepares any shell to build Aurestia, on the owner's PC and everywhere else.

**Read:** [orchestration](../orchestration.md), [decisions](../decisions.md)

## Interfaces

- `tools/enter.ps1 [-LowMemory] [-Tools] [-Json]` (Windows PowerShell 5.1 and 7) and `tools/enter.sh` (sourced).
- After it runs: `cargo`, `link.exe` and the Windows SDK work; `CARGO_TARGET_DIR`, `ANDROID_HOME`, `JAVA_HOME`, `ANDROID_NDK_HOME` are set when available.

## Tests first

`tools/tests/enter.test.ps1`, run in a fresh `powershell -NoProfile`:
- `links_a_build_script`: a temporary crate with a `build.rs` passes `cargo check`. Without `enter` this fails on the owner's PC with `LNK1181: cannot open input file 'kernel32.lib'`.
- `git_link_does_not_win`: `(Get-Command link.exe).Source` is under `VC\Tools\MSVC`.
- `never_targets_c_drive`: with `AU_TARGET_DIR=C:/x` it stops with a clear message.
- `is_idempotent`: running it twice leaves `PATH` the same length as running it once.

## Build

- Find MSVC in this order: `AU_VCVARS`, `vswhere`, `E:\Visual Studio 2022\VC\Auxiliary\Build\vcvarsall.bat`. Import its environment only when `INCLUDE` or `LIB` is missing.
- Move `*\Git\usr\bin` to the end of `PATH` instead of removing it: `git push` in tests needs its helpers.
- `CARGO_TARGET_DIR` = `AU_TARGET_DIR`, else `../au-target` next to the main checkout, the same folder for every worktree. Also `CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_PROFILE_TEST_DEBUG=0`, `CARGO_BUILD_JOBS=4` (1 with `-LowMemory`).
- Android: `ANDROID_HOME`, else `E:\Android\Sdk`; newest NDK inside it; `JAVA_HOME` from Android Studio's `jbr`.
- Warn when a drive it uses has under 5 GB free, and print how to move `CARGO_HOME` and `GRADLE_USER_HOME`.
- The owner's `D:/Files/Projects/Zafkiel/tools/Enter-Zafkiel.ps1` solves the same problem and may be copied from.
- `rust-toolchain.toml`: 1.100.1 (GPUI 0.3 does not build with 1.99), `rustfmt`, `clippy`, targets `x86_64-pc-windows-msvc`, `wasm32-unknown-unknown`, `aarch64-linux-android`, `x86_64-linux-android`.
- `.cargo/config.toml`: `--cfg getrandom_backend="wasm_js"` for `wasm32-unknown-unknown`.
- Installs missing tools with fixed versions (`dependencies.md`, Tools) when called with `-Tools`; says what is missing otherwise.
- `LICENSE` is the unmodified GPL-3.0 text. `.gitignore` keeps `.tri/.local/` and adds `target/`, `spikes/*/target/`, `android/**/build/` and what must never be committed: `.env`, signing keys.

## Verify

```sh
powershell -NoProfile -File tools/tests/enter.test.ps1
```

## Done when

- All four tests pass on the owner's PC.
- `README.md` says what Aurestia is, its status, and links to `plan/README.md`.

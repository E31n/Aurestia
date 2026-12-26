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

**Goal:** One command prepares a build shell without assuming a particular drive layout.

**Read:** [orchestration](../orchestration.md), [decisions](../decisions.md)

## Interfaces

- `tools/enter.ps1 [-LowMemory] [-Tools] [-Json]` (Windows PowerShell 5.1 and 7) and `tools/enter.sh` (sourced).
- After it runs: `cargo`, `link.exe` and the Windows SDK work; `CARGO_TARGET_DIR`, `ANDROID_HOME`, `JAVA_HOME`, `ANDROID_NDK_HOME` are set when available.

## Tests first

`tools/tests/enter.test.ps1`, run in a fresh `powershell -NoProfile`:
- `links_a_build_script`: a temporary crate with a `build.rs` passes `cargo check` and finds the Windows SDK libraries.
- `git_link_does_not_win`: `(Get-Command link.exe).Source` is under `VC\Tools\MSVC`.
- `system_drive_depends_on_checkout` allows a checkout on the system drive and prevents a checkout on another drive from redirecting builds to the system drive.
- `discovers_tools_in_a_different_checkout` checks Visual Studio discovery, a clone-specific Android SDK, environment overrides and a JDK on PATH.
- `is_idempotent`: running it twice leaves `PATH` the same length as running it once.

## Build

- Honor `AU_VCVARS` or reuse a configured x64 developer shell. Otherwise find MSVC through the clone's `aurestia.vcvars`, `VSINSTALLDIR` or `vswhere.exe`.
- Move `*\Git\usr\bin` to the end of `PATH` instead of removing it: `git push` in tests needs its helpers.
- `CARGO_TARGET_DIR` = `AU_TARGET_DIR`, else `../au-target` next to the main checkout, the same folder for every worktree. Also `CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_PROFILE_TEST_DEBUG=0`, `CARGO_BUILD_JOBS=4` (1 with `-LowMemory`).
- Honor Android and Java environment variables. Use [Windows tool discovery](../../tools/README.md#custom-windows-installations) and select the newest complete NDK in the SDK unless `ANDROID_NDK_HOME` is set.
- Warn when a drive it uses has under 5 GB free, and print how to move `CARGO_HOME` and `GRADLE_USER_HOME`.
- `rust-toolchain.toml`: 1.100.1 (GPUI 0.3 does not build with 1.99), `rustfmt`, `clippy`, targets `x86_64-pc-windows-msvc`, `wasm32-unknown-unknown`, `aarch64-linux-android`, `x86_64-linux-android`.
- `.cargo/config.toml`: `--cfg getrandom_backend="wasm_js"` for `wasm32-unknown-unknown`.
- Installs missing tools with fixed versions (`dependencies.md`, Tools) when called with `-Tools`; says what is missing otherwise.
- `LICENSE` is the unmodified GPL-3.0 text. `.gitignore` keeps `.tri/.local/` and adds `target/`, `spikes/*/target/`, `android/**/build/` and what must never be committed: `.env`, signing keys.

## Verify

```sh
powershell -NoProfile -File tools/tests/enter.test.ps1
```

## Done when

- The setup tests pass in a fresh Windows shell.
- `README.md` says what Aurestia is, its status, and links to `plan/README.md`.

# Tools

## enter: prepare a shell

Run it in the process that builds. It changes only that process.

```powershell
& ./tools/enter.ps1; cargo check          # Windows PowerShell 5.1 or PowerShell 7
```

```sh
. tools/enter.sh && cargo check           # Linux and macOS, bash or zsh, inside the checkout
```

| Option | Does |
|---|---|
| `-Tools`, `--tools` | Installs the Rust toolchain of `rust-toolchain.toml` and the helper programs in the versions of [dependencies](../plan/dependencies.md). Do this once per machine, alone: two `rustup` at the same time break each other |
| `-LowMemory`, `--low-memory` | One build job at a time |
| `-Json` | For scripts (Windows): prints what it found, warnings included, as JSON and nothing else |

What it sets:

- **`CARGO_TARGET_DIR`**: `../au-target`, next to the main checkout. Every worktree shares it, so builds wait for each other and libraries are built once. On Windows it refuses the system drive when the checkout is on another one.
- **Visual Studio's C++ tools** (Windows), and its `link.exe` before the one Git brings along. Without that, builds end with `LNK1181: cannot open input file 'kernel32.lib'`.
- **No incremental files and no debug info**, which would fill the disk, and 4 build jobs.
- **`ANDROID_HOME`, `ANDROID_NDK_HOME`, `JAVA_HOME`** when they are found.
- **A C compiler for the browser** (`CC_wasm32_unknown_unknown`) so SQLite can build. The script looks for Clang with the WebAssembly target.
- **LLVM on Windows** from a standalone installation or the Android NDK. Run `& ./tools/enter.ps1 -Json` to see `llvmBin` for the command-line tools and `libclangPath` for Rust bindgen. See [Windows builds](../plan/COMMON.md#commands) for the local paths and how to restore the optional DLL.
- A warning when a drive it uses has less than 5 GB free.

Your own settings win: `AU_TARGET_DIR`, `AU_VCVARS` (path of `vcvarsall.bat`), `AU_MIN_FREE_GB`, `ANDROID_HOME`, `ANDROID_NDK_HOME`, `JAVA_HOME`, `CC_wasm32_unknown_unknown`. Windows also respects `AU_LLVM_BIN`, `AR_wasm32_unknown_unknown` and `LIBCLANG_PATH`.

Tests: `powershell -NoProfile -File tools/tests/enter.test.ps1`. They take about half a minute.

## Build profiles

| Command | For |
|---|---|
| `cargo test -p <crate>` | Everyday work. Sound, pictures, text and the database are optimised even here |
| `cargo test --release -p <crate>` | Tests with a time budget |
| `cargo build --profile dist -p aurestia-desktop --features full` | What people install |
| `cargo build --profile web -p aurestia-web --target wasm32-unknown-unknown` | The browser app |

A first `cargo check --workspace` goes through about 1 100 libraries and took 5 minutes with two jobs on the owner's PC. With all tests the build folder grows to about 9 GB, and the browser adds 2.5 GB.

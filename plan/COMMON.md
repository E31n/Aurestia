# Common brief

Applies to every task. Read this, then your task card, then the docs it lists.

## Rules

- Do exactly the card. Something missing or wrong in it: stop and report, do not improvise a contract.
- Touch only the card's `resources`. `tri validate` rejects anything else, including `Cargo.lock`.
- Write the listed tests first and watch them fail. Then implement.
- Never push, rebase, force, reset, or edit another worktree. Never run `tri` yourself unless you coordinate.
- Delete only what you made yourself, by its full name, after looking inside. Others work on this PC at the same time. Temporary files go into a folder nobody else can have, `au-tmp/<card>-<random>/` next to the main checkout, never on C:. Remove that folder at the end, never `au-tmp`.
- No `todo!`, `unimplemented!`, `unwrap()`/`expect()` outside tests, `#[ignore]`, `allow(dead_code)`, faked success, or weakened asserts.
- Never commit secrets, real server addresses, copyrighted art, or copyrighted lyrics. Test lyrics and audio are made up.

## Commands

Windows: always through PowerShell, always load the environment first. Git Bash picks the wrong `link.exe`, and the MSVC paths are not set globally on the owner's PC.

```powershell
powershell -NoProfile -Command "& ./tools/enter.ps1; cargo test -p <crate> --locked --test <name>"
powershell -NoProfile -Command "& ./tools/enter.ps1; cargo clippy -p <crate> --all-targets --locked -- -D warnings"
powershell -NoProfile -Command "& ./tools/enter.ps1; cargo fmt --all --check"
```

LLVM 19.0.1 is installed on this PC in `E:\Android\Sdk\ndk\28.2.13676358\toolchains\llvm\prebuilt\windows-x86_64\bin`. A fresh shell may not see it. The startup script finds it from the selected NDK, puts it on the process PATH after Visual Studio, and prints the directory. Run `& ./tools/enter.ps1 -Json` to see `llvmBin`, or `& ./tools/enter.ps1` followed by `clang --version` and `llvm-ar --version` in the same shell. Set `AU_LLVM_BIN` to point at another LLVM bin directory. Explicit `CC_wasm32_unknown_unknown` and `AR_wasm32_unknown_unknown` settings win independently.

Rust `bindgen` also loads a 64-bit `libclang.dll`. On this PC the startup script finds it in the main checkout's ignored `.tri/.local/tools/libclang/clang/native` directory, including from linked worktrees. The JSON field is `libclangPath`. An explicit `LIBCLANG_PATH` wins, followed by the DLL beside Clang, then the local copy. To restore just that optional package, run `python -m pip install --only-binary=:all: --no-deps --target .tri/.local/tools/libclang libclang==18.1.1` from the main checkout. The Android SDK's 32-bit `libclang_android.dll` cannot serve a 64-bit build.

Linux and macOS: `. tools/enter.sh && cargo test -p <crate> --locked --test <name>`

- `enter` sets one shared `CARGO_TARGET_DIR`, no incremental files and no debug info. Never create another target directory. Never build on C:.
- Android: `powershell -NoProfile -Command "& ./tools/enter.ps1; cd android; ./gradlew :<module>:testDebugUnitTest"`
- Test only what you touched. The coordinator runs `tools/check.py` before merging and the full suite every fifth merge.
- Never start a GitHub workflow and never give one an automatic trigger.

## Code

- Rust 1.100, edition 2024. `cargo fmt`, clippy clean. Kotlin: ktlint defaults.
- Small files, one purpose each. Over about 400 lines, split.
- Errors are `CoreError` with the right `ErrorCode`. No `anyhow` in library crates.
- Time, sleeping and spawning only through `Runtime`. Randomness takes a seed.
- Must also build for `wasm32-unknown-unknown` unless the crate is native-only (`au-platform` native modules, `au-cast`, `apps/desktop`, `apps/ctl`).
- `tracing` for logs, never `println!`. No tokens, queries with secrets, or user file paths in logs.
- Comments say why, not what.
- User-visible text goes through `t!` and the module's own `.ftl` file.

## Borrowed code

- Allowed: GPL-3.0-only or GPL-compatible (MIT, Apache-2.0, BSD, MPL-2.0, LGPL). Put a `NOTICE.md` in the module folder you port into: file, origin, commit, licence. REL-01 collects them.
- Not allowed: AGPL (including `@applemusic-like-lyrics/*`), Fraunhofer FDK AAC, anything without a licence.
- sympHH may be ported (GPL-3.0-only). Keep its copyright line in the file you port into.

## Commits

- Small and conventional: `feat(au-audio): decode opus`, `test(au-store): cover rename`. Scope = crate or module.
- No `Co-Authored-By`, no "Generated with" lines, whatever your tool suggests. No names of AI tools, models or agents: not in messages, branches, comments or documents. Only where the software itself needs them.
- Author and committer are the owner's account, as Git is set up here. Never change that setup.
- Commit on your task branch only. Leave nothing uncommitted.

## Finish with

Before you report: read your whole diff once, as if a stranger had written it.

1. Commits made (`git log --oneline develop..HEAD`).
2. Test, clippy and fmt output, pasted.
3. Anything not done, any `[verify]` you resolved, any surprise for the next task, and any code of yours that nothing calls yet, with the card that will.
4. A decision worth keeping: one proposed row for `plan/decisions.md`. The coordinator adds it; you do not edit that file.

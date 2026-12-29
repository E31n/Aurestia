# Contributing to Aurestia

A short bug report, a clearer setup instruction or a small regression test can help someone get back to listening. You can [open an issue](https://github.com/E31n/Aurestia/issues/new/choose) without building Aurestia.

**Suspect a vulnerability or a privacy leak?** Follow the [security policy](SECURITY.md) before posting anything. Keep the details out of public issues and pull requests.

## Start with the problem

- **Bug reports** work best with the version or commit, platform, source type (such as local files or Jellyfin), shortest steps to reproduce, expected result and actual result. Mention whether it happens every time.
- **Feature requests** should describe what you want to do and where the current workflow gets in the way. Check the [platform guide](docs/FEATURES.md) and existing issues first. Discuss large changes, new dependencies and shared API changes before writing a patch.
- **Documentation fixes** can go straight to a small pull request. For setup instructions, say which platform and shell you used.

## Work on a branch

Start a topic branch from `develop` and target **`develop`** in your pull request. Keep one change per PR. Maintainers verify the proposed commit before merging it into `develop`. After review and owner approval, batches move to `critical`, the branch used for [release tags](docs/RELEASING.md). Leave merges, workflow runs, tagging and publishing to the maintainers.

Use the [architecture map](docs/ARCHITECTURE.md#where-to-make-a-change) to find the relevant crate or module. The Rust engine serves desktop, Android and web. For changes to shared behavior, consider all three clients, including the browser’s storage and networking limits.

## Run a local build

Install Git and [rustup](https://rustup.rs/). The repository pins Rust and the cross-compilation targets in [rust-toolchain.toml](rust-toolchain.toml). Start at the checkout root. Run the environment script **in the same shell** as Cargo or Gradle. The `-Tools` or `--tools` flag installs the pinned toolchain and helper programs on first setup. Omit the flag in subsequent shells. For Android or web, skip the desktop `cargo run` command.

### Windows

Install Visual Studio’s Desktop development with C++ workload and the Windows SDK. Use PowerShell so Cargo picks up the MSVC linker.

```powershell
& ./tools/enter.ps1 -Tools
cargo run --locked -p aurestia-desktop --features full
```

If Clang or bindgen fails, run `& ./tools/enter.ps1 -Json` and look at `llvmBin` and `libclangPath`. See the [build environment guide](tools/README.md) for custom installations and build folders.

### Linux and macOS

On Linux, install the [desktop build dependencies](docs/INSTALL.md#building-from-source) listed for Ubuntu or their equivalents for your distribution. On macOS, install the Xcode Command Line Tools. Use Bash or Zsh.

```sh
. tools/enter.sh --tools
cargo run --locked -p aurestia-desktop --features full
```

### Android

Install JDK 21 and the Android SDK platform and NDK versions in the [Android version catalog](android/gradle/libs.versions.toml). The tools flag above installs `cargo-ndk`. Set `JAVA_HOME`, `ANDROID_HOME` and `ANDROID_NDK_HOME` if discovery fails.

After running the environment script, switch to `android/` and run `.\gradlew.bat :app:assembleDebug` in PowerShell or `./gradlew :app:assembleDebug` in Bash. Gradle builds the native libraries and generates the Kotlin bindings.

### Web and relay

Follow the [web build and run guide](apps/web/README.md#build-and-run) for the matching Trunk, wasm-bindgen, Binaryen and Node.js versions. You’ll need Clang with WebAssembly support and, for release builds, FFmpeg with `libwebp`. Use the guide’s release profile settings and serve the resulting `apps/web/dist/` at the origin root on loopback or HTTPS. See the [deployment guide](deploy/README.md) before exposing a relay to a network.

## Keep examples safe to share

Use original fixtures. Generate a short tone or silence in a test, write fictional lyric lines and track names, and use simple shapes for artwork. Keep real libraries, downloaded tracks, copied lyrics, album covers, character packs and third-party dictionaries out of the patch and screenshots.

Review logs, images and recordings before attaching them. Remove credentials, server addresses, account names, personal paths and private playlists. Share the smallest useful excerpt. Never attach an entire profile or backup.

Aurestia uses [GPL-3.0-only](LICENSE). Submit work you have the right to contribute under that license. For permitted third-party code, preserve copyright and license notices and record the file, source, upstream commit and license in the module’s `NOTICE.md`. See the [rules for borrowed code](plan/COMMON.md#borrowed-code) and [project notices](NOTICE.md). Exclude AGPL code, Fraunhofer FDK AAC and material without a license.

## Prepare the pull request

1. Add a focused regression test for a bug fix when possible. Run the smallest relevant set, such as `cargo test --locked -p au-queue` for the queue crate. Documentation-only changes usually need just a careful read.
2. Keep Rust formatted with `cargo fmt` and address Clippy warnings in the affected crate. Follow the existing Kotlin style and ktlint defaults. Update the relevant guides when behavior or setup changes.
3. Use small conventional commits scoped to the crate or module, such as `fix(au-queue): preserve the current track after a reorder`. **Every commit** must add or refine a meaningful entry under `## [Unreleased]` in [CHANGELOG.md](CHANGELOG.md), including documentation and tooling changes. Combine related changes in one entry.
4. Fill out the [pull request template](.github/PULL_REQUEST_TEMPLATE.md). Link the issue if there is one, explain the change and list commands, results, manual steps and platforms you actually tried. Call out anything untested. For visual changes, include sanitized before and after images or recordings.

GitHub Actions workflows run manually. Opening a PR does not start CI. Keep workflows manual-only (`workflow_dispatch`).

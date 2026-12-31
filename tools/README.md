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
- **LLVM on Windows** from a standalone installation or the Android NDK. Run `& ./tools/enter.ps1 -Json` to see `llvmBin` for the command-line tools and `libclangPath` for Rust bindgen. See [Windows builds](../plan/COMMON.md#commands) for how to restore the optional DLL.
- A warning when a drive it uses has less than 5 GB free.

Your own settings win: `AU_TARGET_DIR`, `AU_VCVARS` (path of `vcvarsall.bat`), `AU_MIN_FREE_GB`, `ANDROID_HOME`, `ANDROID_NDK_HOME`, `JAVA_HOME`, `CC_wasm32_unknown_unknown`. Windows also respects `AU_LLVM_BIN`, `AR_wasm32_unknown_unknown` and `LIBCLANG_PATH`.

### Custom Windows installations

The script can reuse an x64 developer shell or locate Visual Studio through `VSINSTALLDIR` and `vswhere.exe`. It looks for the Android SDK in `ANDROID_HOME`, `ANDROID_SDK_ROOT` and the standard location under `LOCALAPPDATA`. For Java it checks `JAVA_HOME`, Android Studio's bundled runtime and JDKs with `javac.exe` on `PATH`.

If Visual Studio is unregistered or the SDK lives elsewhere, you can save the paths once for this clone and its linked worktrees. Set the environment variables above to your actual paths first, then run the relevant command.

```powershell
git config --local aurestia.vcvars $env:AU_VCVARS
git config --local aurestia.androidSdk $env:ANDROID_HOME
```

Environment variables take precedence over these local settings. Git keeps them out of commits. Use `git config --local --unset aurestia.vcvars` or `git config --local --unset aurestia.androidSdk` to remove them.

Tests: `powershell -NoProfile -File tools/tests/enter.test.ps1`. They take about half a minute.

## Build profiles

| Command | For |
|---|---|
| `cargo test -p <crate>` | Everyday work. Sound, pictures, text and the database are optimised even here |
| `cargo test --release -p <crate>` | Tests with a time budget |
| `cargo build --profile dist -p aurestia-desktop --features full` | What people install |
| `cargo build --profile web -p aurestia-web --target wasm32-unknown-unknown` | The browser app |

### Library and playback benchmarks

Run these on an idle machine. The release tests seed 50,000 synthetic tracks in memory, verify ordering and search results, and enforce time limits. The scroll test issues 60 page requests for each of two sort orders. The search test reports first lookup and index load times separately from 200 warm lookups.

```powershell
& ./tools/enter.ps1
cargo test --locked --release -p au-store --test library --test search -- budget --nocapture --test-threads=1
cargo test --locked -p au-engine --test playback --test session -- stress:: crash_after_skip
```

| Operation | Release limit |
|---|---|
| Import | Under 20 s |
| First and middle pages | Under 10 ms and 20 ms respectively for every sort |
| Scrolling | 95th percentile under 20 ms for each sort |
| Warm search | 95th percentile under 16 ms |

To compare Windows builds, use the same local test file, output device, display scale and window size. Let playback settle first. Run the sampler separately during ordinary playback, visible Halo playback and minimized playback, changing the scenario and output file name each time.

```powershell
$player = Get-Process -Name aurestia-desktop
./tools/measure-player.ps1 -ProcessId $player.Id -Scenario halo -Seconds 30 |
    Export-Csv "$env:TEMP/aurestia-halo.csv" -NoTypeInformation
```

CPU is normalized to total logical processor capacity. GPU is the busiest engine for that process in each sample. Working set, private committed memory and GPU memory are separate measures and overlap. Do not add them. Missing GPU counters produce blank cells. Compare repeated runs on the same machine before attributing a change to the build.

### Compare allocators on Windows and Linux

Run from the repository root on an idle machine with the normal native build tools and Python 3.

Windows (PowerShell)

```powershell
& ./tools/enter.ps1
python tools/allocator.py
```

Linux (Bash)

```bash
. tools/enter.sh
python3 tools/allocator.py
```

The driver builds the same release example twice, once with the system allocator and once with mimalloc. Only the example sets a global allocator. It alternates run order for six pairs of fresh processes and prints each observation and the median for each build. Use `--pairs 10` for a longer run. Compare results within the same OS, machine and filesystem. On Linux, keep the reported libc version with the results.

Each process uses four Tokio workers, generated metadata and a temporary on-disk SQLite database. It seeds 500 tracks and times matching and importing another 10,000 in batches of 500. The database and executables are temporary. The player's profile and music files are never opened.

| Metric | What it measures |
|---|---|
| `import_ms` | Time through the last SQLite write, excluding fixture generation and setup |
| `page_p95_ms` | 95th percentile for loading the first 100 tracks sorted by title during import. Excludes UI rendering |
| `dsp_p95_us`, `over_budget` | Processing time for 480 stereo frames at 48 kHz with ten EQ bands, and the number of blocks taking over 10 ms. Excludes scheduling delays, decoding and sound hardware |
| `handoff_ms` | Separate stress workload after import. Four producers deserialize 400,000 track records in total and send batches through a bounded channel for another thread to drop |
| `peak_mib` | Process peak working set on Windows or Linux `VmHWM`, sampled every 20 ms across both workloads. Includes SQLite and other native allocations |

The handoff workload isolates the pattern described in [Dial9's allocator investigation](https://dial9-rs.github.io/blog/allocator-contention-in-a-tokio-service/). Check the import, page, audio and memory results before changing a platform's default.

### Optional desktop theme packs

The standard build includes all skins. To ship just Signal with the linked character and album-driven colors, set `AURESTIA_THEME_BUNDLE=signal` for the desktop build only. The small preset descriptions stay in the app. Keep the app and its catalog from the same checkout. The existing lobby pack import remains available for user-created themes.

```powershell
& ./tools/enter.ps1
python tools/theme_bundle.py build ./out/themes
$env:AURESTIA_THEME_BUNDLE = 'signal'
try {
    cargo test --locked -p au-theme --test optional
    if ($LASTEXITCODE) { throw 'Theme verification failed' }
    cargo build --locked --profile dist -p aurestia-desktop --features full
} finally {
    Remove-Item Env:AURESTIA_THEME_BUNDLE
}
```

Keep `catalog.json` with the executable. The ZIPs can stay in that directory for offline installation or live on an HTTPS server. The command below installs one theme into the directory containing `aurestia.db`. Set the path to match the profile. Append `--cdn https://your-host.example/themes/` to fetch just that ZIP. No server is contacted without this option.

```powershell
python tools/theme_bundle.py install ./out/themes/catalog.json snowline --data-dir ./profile/data
```

Restart the app. Only matching, complete packs appear. An existing theme directory is never overwritten. To disable an optional theme, move its folder out of the profile's `data/themes` directory while the app is closed. This preserves custom documents. The complete build ignores this directory. Keep the normal test suite in the complete configuration because its fixtures use every bundled skin.

A first `cargo check --workspace` goes through about 1 100 libraries and took 5 minutes with two jobs on the owner's PC. With all tests the build folder grows to about 9 GB, and the browser adds 2.5 GB.

## Desktop animation and dictionary packs

The standard desktop build keeps every theme. Leave `AURESTIA_THEME_BUNDLE` unset.
The `ja` feature, included in `full`, supports an external IPADIC dictionary. Use
`--features full,ja-embedded` for a self-contained Japanese build.

Prepare optional content from local files. Either input can be omitted. The model
directory contains `manifest.json` and its model folders. The compiled Lindera
IPADIC directory contains `dict.words`, the other tables and `NOTICE.txt`.
Use the dictionary version that matches the build.

```powershell
python tools/optional_packs.py --models <models-directory> --dictionary <ipadic-directory> --out <exe-directory>/aurestia-packs
python -m unittest tools.tests.test_optional_packs
```

Keep the trusted `aurestia-packs/catalog.json` beside the executable in its
own directory. Keep the corresponding ZIPs there for local installs. To prepare a
smaller distribution, pass `--cdn https://your-host.example/packs/`, host only
the named ZIPs on that server and include only the catalog in the distribution.
The tool never uploads files. Keep generated content outside the repository.
Check redistribution permissions and include the applicable notices before publishing.

The theme selector offers one animation per exact match. Settings > Lyrics offers
the dictionary. An explicit install uses a local ZIP first. Remote installs respect
offline-only mode. The installer checks size and SHA-256 and stages each directory
under the profile's `data/packs` before publishing it. Installed packs can be used
offline across restarts with the same catalog. An explicitly selected animation
clip still takes priority. Remove a pack by moving its hash directory out of
`data/packs` while the app is closed.

+++
id = "PLT-02"
title = "Paths, secrets, one running copy"
milestone = "M1"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-04"]
resources = [
  "crates/au-platform/src/paths/",
  "crates/au-platform/src/secrets/",
  "crates/au-platform/src/instance/",
  "crates/au-platform/src/runtime/",
  "crates/au-platform/tests/base.rs",
  "crates/au-platform/src/network/",
  "crates/au-platform/src/battery/",
]
requirements = ["R-Q-04"]
+++

# PLT-02 · Paths, secrets, one running copy

**Goal:** Data sits where the system expects it, and passwords only in the system keychain.

**Read:** [01-core](../contracts/01-core.md), [architecture](../architecture.md)

## Interfaces

```rust
pub struct Paths { pub config: PathBuf, pub data: PathBuf, pub cache: PathBuf, pub logs: PathBuf }   impl Paths { pub fn system() -> Result<Self, CoreError>; pub fn portable(dir: &Path) -> Self; }
pub struct DesktopPlatform;  impl DesktopPlatform { pub fn new(paths: Paths) -> Result<Arc<Self>, CoreError>; }   // implements Platform
pub struct KeyringSecrets;   pub struct TokioRuntime;   pub struct DiskFiles;     // implement SecretStore, Runtime and Files
pub fn single_instance(name: &str, on_second: impl Fn(Vec<String>) + Send + 'static) -> Result<InstanceGuard, AlreadyRunning>;
```

## Tests first

- `portable_mode`: a file `aurestia-portable` next to the program keeps everything beside it.
- `no_keychain_falls_back`: without a system keychain, secrets go to a file only the user can read, and `warnings()` says `SecretsInFile`. Never into the database or a log.
- `chosen_file_is_read`: `read_chosen` reads a file outside `Dirs`, up to the limit it is given; a folder, a missing file and a bigger one are errors.
- `second_start_forwards_arguments` and exits.
- `files_are_whole_or_absent`: ending the program in the middle of `write` leaves the old file. A path with `..` or outside `Dirs` is refused.
- `log_files_rotate`: 5 files of 5 MB; redaction test on tokens, passwords and home folder paths.

## Build

- `keyring` 4.2. Service name `Aurestia`, account = the secret's key.
- `network()` and `battery()` call `network::watch()` and `battery::watch()`: stubs saying `Unmetered` and `None` until PLT-03.
- Windows: `%APPDATA%\Aurestia`, cache in `%LOCALAPPDATA%`. Linux: XDG. macOS: `~/Library`.

## Verify

```sh
cargo test -p au-platform --locked --test base
```

## Done when

- Works on Windows. `cargo check` for Linux and macOS runs in the next hand-started workflow; note that it is still open.

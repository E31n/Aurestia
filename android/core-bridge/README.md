# Android bridge

Screens consume CoreClient from AurestiaApplication.core. Use FakeCore in previews and JVM tests.
Use contractJson when serializing a contract. After changes to au-contracts run
`python android/core-bridge/generate.py` from the checkout root and commit both Kotlin files.
`python android/core-bridge/generate.py --check` detects drift.

## Local music

Use the system document picker and explain that import stores private copies before opening
it. Pass a non-null `OpenDocumentTree` result to `core.importMusicFolder(applicationContext, uri)`.
For Downloads, volume roots or individual tracks, pass a nonempty `OpenMultipleDocuments`
result to `core.importMusicFiles(applicationContext, uris, localizedSourceName)`. Call either
from a coroutine while the temporary grant is valid. In an activity, the folder shortcut is
`val pick = registerMusicFolderPicker(core, lifecycleScope) { result -> … }` during onCreate.

The native provider reads only directories under `noBackupFilesDir/music`. No broad storage
permission or persistent URI grant is needed. The originals are untouched. Reimporting a tree
replaces its snapshot, including subdirectories. Individual file picks accumulate in one
source, keyed by document URI so equal display names can coexist. Picking the same document
again replaces its copy. Removing a source leaves its files in app storage until app data
is cleared or that snapshot is replaced.

Each selection is staged separately. Allow room for all new bytes alongside the previous
copies and 64 MiB free. A batch may contain up to 10,000 audio files and 4 GiB. Tree traversal
also limits entries and depth. Cancelling during the copy discards staging. Once registration
starts, the bridge finishes the swap or restores the previous snapshot on failure. A new or
re-enabled source must appear in the source list within 15 seconds. An existing enabled
source gets a full rescan. The returned count measures copied files, not indexed tracks.
Zero means no supported files. Handle `MusicImportException`, other I/O or provider errors
and security failures, and propagate coroutine cancellation.

## Building

From a Windows checkout with the Android SDK and JDK configured, run in PowerShell

    & ./tools/enter.ps1
    rustup target add aarch64-linux-android x86_64-linux-android
    cargo install cargo-ndk@4.1.2 --locked
    Set-Location android
    ./gradlew.bat :app:assembleDebug

The two installation commands are only needed once. The native tasks use ANDROID_NDK_HOME
or the catalog NDK under sdk.dir or ANDROID_HOME. Gradle builds both ABIs and generates Kotlin
from the actual arm64 library. Keep core-bridge's build/rust/release/jniLibs with the release
for native crash reports. The app packages stripped copies.

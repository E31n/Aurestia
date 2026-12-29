# Android bridge

Screens consume CoreClient from AurestiaApplication.core. Use FakeCore in previews and JVM tests.
Use contractJson when serializing a contract. After changes to au-contracts run
`python android/core-bridge/generate.py` from the checkout root and commit both Kotlin files.
`python android/core-bridge/generate.py --check` detects drift.

## Local music

The phone has one editable in-place source. For all device audio, request
`audioPermission` at runtime and call `core.indexDeviceAudio(context, localizedName)`.
This indexes MediaStore audio on the available volumes. For one or more folders,
collect `OpenDocumentTree` results one at a time and pass the complete nonempty list
to `core.indexMusicTrees(context, uris, localizedName)` while the temporary grants
are valid. Android may require picking a subfolder. The bridge persists read access,
including for disabled sources, and releases dropped trees after a source edit or
removal. The one-folder shortcut `core.importMusicFolder(context, uri)` also indexes
in place.

The returned count is the number of selected roots. The source worker scans in the
background after registration, on restart and on request. It follows subfolders,
deduplicates documents within a provider and sends metadata in batches to Rust.
Media3 opens original content URIs. Reconnect unavailable storage or reselect folders
after access is revoked. Editing this source leaves older private imports alone.

For an explicit copy, pass an `OpenMultipleDocuments` selection to
`core.importMusicFiles(context, uris, localizedName)`. Picks accumulate in a separate
private source, keyed by document URI. A batch may contain up to 10,000 audio files
and 4 GiB. Allow room for new copies alongside old ones and 64 MiB free. Cancelling
during copying discards staging. Once registration starts, the bridge finishes the
swap or restores the previous snapshot. The result counts copied files. Zero means
no supported files. Handle `MusicImportException`, I/O and security failures, and
propagate coroutine cancellation.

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

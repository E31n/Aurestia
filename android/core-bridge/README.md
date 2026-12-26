# Android bridge

Screens consume CoreClient from AurestiaApplication.core. Use FakeCore in previews and JVM tests.
Use contractJson when serializing a contract. After changes to au-contracts run
`python android/core-bridge/generate.py` from the checkout root and commit both Kotlin files.
`python android/core-bridge/generate.py --check` detects drift.

## Local music

In onCreate register `val pick = registerMusicFolderPicker(core, lifecycleScope) { result -> … }` and invoke `pick()` from the add-folder button. If using a Compose OpenDocumentTree launcher instead, on a non-null result,
call `core.importMusicFolder(applicationContext, uri)` from a coroutine while the read grant is valid.
It returns the number of files imported. Handle IOException, SecurityException and cancellation.
Explain the storage cost before launching the picker.

The local provider opens native paths for tags, artwork, scanning and playback. A document tree
only grants access via ContentResolver. Import streams each supported audio file to private
noBackupFilesDir/music, preserves subdirectories and atomically replaces a completed copy.
This needs enough free space for the copies and one replacement. No broad storage permission
or persistent folder grant is used. The original files are never changed. Pick the same folder
again to update files and request another scan. Removing originals or detaching the library
source leaves imported copies in app storage. Clearing app data removes them.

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

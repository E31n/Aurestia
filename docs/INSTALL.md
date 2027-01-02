# Install Aurestia

[Downloads](https://github.com/E31n/Aurestia/releases) · [First steps](FEATURES.md) · [Screenshots](SCREENSHOTS.md)

Open **Assets** on the [v0.1.1 stable release page](https://github.com/E31n/Aurestia/releases/tag/v0.1.1) to see which packages are available. If your platform is missing, [build from source](#building-from-source) or check [earlier releases](https://github.com/E31n/Aurestia/releases). GitHub’s source archives require a separate build.

[What’s new in v0.1.1](releases/v0.1.1.md) · [Install plugins on desktop or Android](FEATURES.md#browse-plugins)

**Back up your profile before upgrading from v0.0.2 or earlier.** The v0.0.3 migration changed the library database for playlist artwork. Keep your backup if you plan to go back.

**Coming from the [first alpha (v0.0.1)](releases/v0.0.1.md)?** Install stable manually. The old download filenames, checksum entries and About screen also say 0.1.0. Verify the file against the release you chose.

## Check a download

Compare the SHA-256 hash with the matching line of `SHA256SUMS` from the same release. Replace `FILE` below with your download’s filename.

```powershell
Get-FileHash .\FILE -Algorithm SHA256
```

```sh
sha256sum FILE
# On macOS
shasum -a 256 FILE
```

## Desktop updates

Starting with v0.0.2, open **Settings → About → Desktop updates**. The player checks GitHub after startup and every six hours. A signed update downloads in the background. Choose **Restart to update** or quit normally to install it after the player saves its state. Closing to the tray keeps the player running. Switch off automatic updates to use **Check and download** manually. Offline-only mode blocks both paths.

For a private repository, enable **Use GitHub CLI** only if you already use `gh` with access to the release. The player asks the CLI to retrieve the release using its existing sign-in. Public checks use HTTPS directly.

Keep the small `aurestia.updates` marker beside the Windows or Linux player. macOS includes it in the app bundle. Use a writable install folder and store profiles outside the macOS bundle. Package-manager installations should omit the marker. Update the optional standalone relay separately.

If GitHub only lists pre-releases, the player reports that no stable release is available. Choose **View releases** to install a pre-release manually.

## Windows

For the archived **v0.0.1 alpha** only, extract `aurestia-0.1.0-windows-x86_64.zip` to a writable folder and run `aurestia-desktop.exe`. This archive also includes the relay. Pass `--portable` to keep your profile beside the executable.

Choose the package by its filename suffix.

- **Setup** (`-windows-x86_64-setup.msi`) installs for your account. It asks for the folder, suggests `%LOCALAPPDATA%\Programs\Aurestia` and adds a Start menu shortcut. Choose a folder that your account can write to, so that Aurestia can update itself. Quit the app and uninstall an older EXE installation before switching to MSI. Your regular profile is kept.
- **Portable** (`-windows-x86_64-portable.zip`) runs from a writable folder. Extract the whole ZIP and double-click `aurestia-desktop.exe`. The included `portable.txt` beside the executable makes Aurestia store its profile there automatically.
- **Relay** (`-windows-x86_64-relay.zip`) contains `aurestia-relay.exe` for [web hosting](#web-and-relay). Neither desktop download includes it.

Unsigned builds may trigger a Windows unknown publisher warning. Check the source and checksum before deciding whether to run them.

Aurestia runs one desktop player per user account. Launching it again brings the player to the front and passes any music files to the running player. To switch profiles, quit Aurestia first, including the tray icon if it is still running. Then start it with the profile you want.

```powershell
.\aurestia-desktop.exe --portable
.\aurestia-desktop.exe --data-dir "D:\MusicProfile"
.\aurestia-desktop.exe "D:\Music\Album\01.flac"
```

The first start of an installed copy asks where Aurestia keeps its own files: the library, downloads, lobbies, plugins and cached covers. The standard folder is `%APPDATA%\Aurestia`, with the cache in `%LOCALAPPDATA%\Aurestia`. You can move everything later with **Settings → Downloads and storage → Data folder**. Aurestia then restarts and moves the files before it opens the library. If that drive is missing at a start, Aurestia says so instead of opening an empty library.

Keep the portable folder when upgrading. Without the marker, Aurestia uses the system profile unless you pass `--portable`. An explicit `--data-dir` takes priority over both.

## Linux

Extract the x86-64 archive and run `./aurestia/aurestia-desktop`. The archive targets a modern glibc desktop. Install ALSA, the XKB and XCB runtime libraries, and a Vulkan driver appropriate to your GPU. Run `ldd ./aurestia/aurestia-desktop` to diagnose missing shared libraries.

For Arch Linux, see the [AUR packaging notes](../packaging/aur/README.md). Until there is an AUR listing, use the Linux archive or build the package locally.

## macOS

Choose `macos-arm64` on Apple silicon or `macos-x86_64` on Intel. Extract the archive and move `Aurestia.app` into Applications. These builds do not carry an Apple Developer ID or notarization. macOS may block the first launch. Keep the adjacent notices and relay if you use them.

## Android

Use an HTTPS server address for streaming. Use only the signed `-android.apk` from the release. It targets Android 8.0 or newer on arm64-v8a and x86_64. Open the APK on the device and follow Android’s installer prompts. An existing debug installation uses a different key. Back up its data before uninstalling it. Updates require the same release signing key.

The signing certificate SHA-256 fingerprint for this release line is
`33:DF:94:54:BB:2B:23:5D:3A:89:ED:FE:F1:8D:1D:06:E5:9B:1A:E5:C2:32:E9:BC:10:E2:32:BE:AF:2A:0F:3C`.

## Web and relay

Extract the web ZIP and the archive containing the relay into the same parent folder. Use the desktop archive for v0.0.1, Linux and macOS, or the separate Relay ZIP for newer Windows builds. From the resulting `aurestia` directory run `./aurestia-relay --web-dir ./web` or `.\aurestia-relay.exe --web-dir .\web`. Open http://127.0.0.1:7700 in a browser. The relay serves runtime configuration as well as the static files. Opening `index.html` as a local file will not start the app.

The relay has no built-in login. Keep it bound to loopback unless you have configured access controls. Read [server setup](../deploy/README.md) for Docker, allowed music servers, HTTPS and proxy headers.

## Building from source

Use the Rust version in [rust-toolchain.toml](../rust-toolchain.toml). Windows needs the Visual Studio C++ workload and Windows SDK. macOS needs Xcode command line tools. On Ubuntu, install the desktop dependencies before following the [build commands](../README.md#build-and-contribute).

```sh
sudo apt-get install build-essential pkg-config clang llvm libclang-dev libasound2-dev libxkbcommon-x11-dev libxcb1-dev libvulkan1 libwayland-dev libfontconfig1-dev
```

The [build environment guide](../tools/README.md) covers helper tools and build folders. See [release builds](RELEASING.md) for Android, web and platform archives.

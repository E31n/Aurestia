<div align="center">

<img src="docs/icon.svg" width="100" alt="Aurestia star">

# Aurestia

**Your music library, with a home screen you can build yourself.**

[![Release](https://img.shields.io/github/v/release/E31n/Aurestia?style=flat-square&color=318477&label=download)](https://github.com/E31n/Aurestia/releases/latest)
[![Platforms](https://img.shields.io/badge/desktop-Windows%20%C2%B7%20Linux%20%C2%B7%20macOS-46516a?style=flat-square)](docs/INSTALL.md)
[![Clients](https://img.shields.io/badge/clients-Android%20%C2%B7%20Web-356e7e?style=flat-square)](docs/INSTALL.md#android)
[![GPL](https://img.shields.io/badge/license-GPL--3.0--only-694e80?style=flat-square)](LICENSE)
[![Support ThunderBlaze on Ko-fi](https://img.shields.io/badge/Ko--fi-Support%20ThunderBlaze-ff5e5b?style=flat-square&logo=kofi&logoColor=white)](https://ko-fi.com/thunderblaze)

[Install](docs/INSTALL.md) · [Features](docs/FEATURES.md) · [Screenshots](docs/SCREENSHOTS.md) · [Architecture](docs/ARCHITECTURE.md) · [Self-host](deploy/README.md)

</div>

[![Witching Hour with Skadi the Corrupting Heart and the live spectrum around the cover of Need You](docs/screenshots/witching.webp)](docs/SCREENSHOTS.md#witching-hour)

Aurestia brings folders, Navidrome and other OpenSubsonic servers, and Jellyfin into one music player. You can start with a single file. No Aurestia account or hosted library is required.

[Build and install](docs/INSTALL.md) · [Release notes](docs/releases/v0.1.0.md)

## Make it yours

Aurestia calls its home screen the **lobby**. Start with one of 13 themes. Keep a large player and a clock on one screen, then build a second around lyrics, playlists and a visualizer. Move the tiles, change their appearance or create your own widgets. The [customization guide](docs/FEATURES.md#build-a-lobby) walks through your first edit.

| [Snowline](docs/SCREENSHOTS.md#snowline) | [Afterimage](docs/SCREENSHOTS.md#afterimage) | [Remnant](docs/SCREENSHOTS.md#remnant) |
| --- | --- | --- |
| [![SilverAsh in the snow beside Japanese lyrics with romanization and translation](docs/screenshots/snowline.webp)](docs/screenshots/snowline.webp) | [![Virtuosa with her cello in the Afterimage lobby](docs/screenshots/afterimage.webp)](docs/screenshots/afterimage.webp) | [![Kal’tsit with lime playback controls in Remnant](docs/screenshots/remnant.webp)](docs/screenshots/remnant.webp) |

[Explore all four lobbies at full size](docs/SCREENSHOTS.md). These desktop captures use optional L2D packs and music from Free Music Archive. The character models and songs are separate downloads.

## When you press play

- **Keep your place.** Switch between independent queues. Add a song next, space out artists in a shuffle, or return to a section with a timestamped bookmark.
- **Find the recording you want.** Browse by folder, artist or album, search across sources, compare versions, build smart playlists and save albums for offline listening.
- **Read along.** Seek from a lyric line, adjust the timing, show pronunciation and translation, or loop a passage while changing speed and pitch.
- **Shape the sound.** Compare EQ curves, look up headphone presets, switch ReplayGain modes, adjust crossfade or mix in rain and other ambient sounds.
- **Change the view.** Follow the cover palette or use a fixed colour scheme. Choose from 12 visualizer styles and tune the ring spacing, rotation and response.
- **Choose what goes online.** Control optional artwork, lyrics, translation, scrobbling and Discord presence. The privacy settings distinguish your configured music sources from third-party services.

See the [feature guide](docs/FEATURES.md) for controls, examples, dependencies and platform limitations.

## Build and contribute

The shared engine is Rust. Desktop and web use GPUI, while Android uses Jetpack Compose and Media3. Start with the [architecture map](docs/ARCHITECTURE.md), [build environment](tools/README.md) and [release instructions](docs/RELEASING.md).

On Windows, run these in the same PowerShell session with Visual Studio C++ tools and Rust installed.

```powershell
& ./tools/enter.ps1 -Tools
cargo run --locked -p aurestia-desktop --features full
```

On Linux or macOS, see the [system dependencies](docs/INSTALL.md#building-from-source) first.

```sh
. tools/enter.sh --tools
cargo run --locked -p aurestia-desktop --features full
```

[Report a problem](https://github.com/E31n/Aurestia/issues) with your platform, version and steps to reproduce. Remove personal paths, server addresses, tokens and private artwork from logs and screenshots.

## Credits and license

Aurestia is [GPL-3.0-only](LICENSE). Read the [third-party notices](NOTICE.md), [type and material credits](assets/skins/SOURCES.md) and [Solar icon credits](ui/au-ui-kit/icons/LICENSE.md). Linked artwork and user-imported character animations belong to their respective rights holders.

If you enjoy Aurestia, [support development on Ko-fi](https://ko-fi.com/thunderblaze).

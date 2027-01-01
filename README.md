<div align="center">

<img src="docs/icon.svg" width="100" alt="Aurestia star">

# Aurestia

**One library for your files and music servers. A home screen you can build yourself.**

[![Version 0.1.1 stable](https://img.shields.io/badge/stable-0.1.1-318477?style=flat-square)](docs/releases/v0.1.1.md)
[![Platforms](https://img.shields.io/badge/desktop-Windows%20%C2%B7%20Linux%20%C2%B7%20macOS-46516a?style=flat-square)](docs/INSTALL.md)
[![Clients](https://img.shields.io/badge/clients-Android%20%C2%B7%20Web-356e7e?style=flat-square)](docs/INSTALL.md#android)
[![GPL](https://img.shields.io/badge/license-GPL--3.0--only-694e80?style=flat-square)](LICENSE)
[![Support ThunderBlaze on Ko-fi](https://img.shields.io/badge/Ko--fi-Support%20ThunderBlaze-ff5e5b?style=flat-square&logo=kofi&logoColor=white)](https://ko-fi.com/thunderblaze)

[Website](https://e31n.github.io/Aurestia/) · [Download](https://github.com/E31n/Aurestia/releases) · [Install](docs/INSTALL.md) · [Changelog](CHANGELOG.md) · [Features](docs/FEATURES.md) · [Screenshots](docs/SCREENSHOTS.md) · [Architecture](docs/ARCHITECTURE.md) · [Self-host](deploy/README.md)

</div>

[![Witching Hour with Skadi the Corrupting Heart and the live spectrum around the cover of Need You](docs/screenshots/witching.webp)](docs/SCREENSHOTS.md#witching-hour)

Aurestia is a music player for **Windows, Linux, macOS, Android and the web**. Open a local file, connect Navidrome or Jellyfin, or browse them together. No Aurestia account is required.

[**v0.1.1**](docs/releases/v0.1.1.md) brings a lighter Lobby, a redesigned Android player and new keyboard controls. [Download a package](https://github.com/E31n/Aurestia/releases/tag/v0.1.1) for your platform. If your copy is the [first alpha](docs/releases/v0.0.1.md), install stable manually. The old files and About screen also say 0.1.0.

On desktop, switch between a custom lobby, a lyric sheet and a fullscreen visualizer without losing your place. The [platform guide](docs/FEATURES.md#scope-of-the-first-release) explains where the clients differ.

[Lyrics](#follow-a-song-line-by-line) · [Visualizers](#see-the-sound) · [Queues](#keep-your-place-across-listening-sessions) · [Smart playlists & EQ](#build-a-playlist-and-tune-the-output) · [Plugins](#extend-your-library-with-plugins) · [Discord](#discord-rich-presence)

## Make it yours

Aurestia calls its home screen the **lobby**. Start with one of 13 themes. Keep a large player and a clock on one screen, then build a second around lyrics, playlists and a visualizer. Move the tiles, change their appearance or create your own widgets. The [customization guide](docs/FEATURES.md#build-a-lobby) walks through your first edit.

| [Snowline](docs/SCREENSHOTS.md#snowline) | [Afterimage](docs/SCREENSHOTS.md#afterimage) | [Remnant](docs/SCREENSHOTS.md#remnant) |
| --- | --- | --- |
| [![SilverAsh in the snow beside Japanese lyrics with romanization and translation](docs/screenshots/snowline.webp)](docs/screenshots/snowline.webp) | [![Virtuosa with her cello in the Afterimage lobby](docs/screenshots/afterimage.webp)](docs/screenshots/afterimage.webp) | [![Kal’tsit with lime playback controls in Remnant](docs/screenshots/remnant.webp)](docs/screenshots/remnant.webp) |

[Explore all four lobbies at full size](docs/SCREENSHOTS.md). These desktop captures use optional L2D packs and music from Free Music Archive. The character models and songs are separate downloads. [Learn how to set up the animation and dictionary packs](tools/README.md#desktop-animation-and-dictionary-packs).

## Follow a song line by line

[![Aurestia Now Playing with Japanese lyrics, romanization and an English translation beside the album cover](docs/screenshots/lyrics.webp)](docs/SCREENSHOTS.md#lyrics)

Click a line to hear it again. **Practice** loops a section between two points, with separate speed and pitch controls. Save a timestamped note to pick up at the same guitar solo tomorrow.

Aurestia checks embedded lyrics, a neighbouring LRC file and your server before trying an optional LRCLIB lookup. Timed words light up as they’re sung. Show readings, romanization and translation together or keep just the original. You can correct the timing in tenths of a second.

[Set up lyrics and practice mode](docs/FEATURES.md#lyrics-bookmarks-and-practice) · [See how the Japanese preview was made](docs/SCREENSHOTS.md#lyrics)

## See the sound

Choose from **18 visualizer styles**. Each can pick up colors from the album cover. Select any preview to see it at full size.

<table>
  <tr>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/ring.webp"><img src="docs/screenshots/visualizers/ring.webp" alt="A pink spectrum wrapped around the cover of Idol" width="100%"></a><br>
      <strong>Ring</strong>
    </td>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/spokes.webp"><img src="docs/screenshots/visualizers/spokes.webp" alt="Violet spokes radiating from the cover of Models" width="100%"></a><br>
      <strong>Spokes</strong>
    </td>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/halo.webp"><img src="docs/screenshots/visualizers/halo.webp" alt="Overlapping mint outlines circling the cover of Butterflies" width="100%"></a><br>
      <strong>Halo</strong>
    </td>
  </tr>
  <tr>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/bars.webp"><img src="docs/screenshots/visualizers/bars.webp" alt="Vertical frequency bars with peak markers" width="100%"></a><br>
      <strong>Bars</strong>
    </td>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/line.webp"><img src="docs/screenshots/visualizers/line.webp" alt="A single pink line tracing frequency peaks" width="100%"></a><br>
      <strong>Line</strong>
    </td>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/fill.webp"><img src="docs/screenshots/visualizers/fill.webp" alt="A lavender spectrum with a shaded area below the line" width="100%"></a><br>
      <strong>Fill</strong>
    </td>
  </tr>
  <tr>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/wave.webp"><img src="docs/screenshots/visualizers/wave.webp" alt="A waveform with two fading echoes" width="100%"></a><br>
      <strong>Wave</strong>
    </td>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/ridges.webp"><img src="docs/screenshots/visualizers/ridges.webp" alt="Rows of golden contours showing recent beats" width="100%"></a><br>
      <strong>Ridges</strong>
    </td>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/matrix.webp"><img src="docs/screenshots/visualizers/matrix.webp" alt="A mint dot grid mirrored across the center" width="100%"></a><br>
      <strong>Dots</strong>
    </td>
  </tr>
  <tr>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/led.webp"><img src="docs/screenshots/visualizers/led.webp" alt="A pink spectrum of illuminated meter segments" width="100%"></a><br>
      <strong>LED</strong>
    </td>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/ascii.webp"><img src="docs/screenshots/visualizers/ascii.webp" alt="Columns of symbols rising with the music" width="100%"></a><br>
      <strong>ASCII bars</strong>
    </td>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/ascii-line.webp"><img src="docs/screenshots/visualizers/ascii-line.webp" alt="A spectrum traced in slashes and dashes" width="100%"></a><br>
      <strong>ASCII line</strong>
    </td>
  </tr>
  <tr>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/burst.webp"><img src="docs/screenshots/visualizers/burst.webp" alt="Radial bars and peak markers around the album artwork" width="100%"></a><br>
      <strong>Burst</strong>
    </td>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/mirror.webp"><img src="docs/screenshots/visualizers/mirror.webp" alt="Frequency bars reflected above and below a central line" width="100%"></a><br>
      <strong>Mirror</strong>
    </td>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/spectrogram.webp"><img src="docs/screenshots/visualizers/spectrogram.webp" alt="Bands of pink and violet showing frequency intensity over time" width="100%"></a><br>
      <strong>Spectrogram</strong>
    </td>
  </tr>
  <tr>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/dots.webp"><img src="docs/screenshots/visualizers/dots.webp" alt="Golden particles suspended above a dotted baseline" width="100%"></a><br>
      <strong>Floating dots</strong>
    </td>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/strings.webp"><img src="docs/screenshots/visualizers/strings.webp" alt="Five gently bending strings in shades of violet" width="100%"></a><br>
      <strong>Strings</strong>
    </td>
    <td align="center" width="33%">
      <a href="docs/screenshots/visualizers/text-wave.webp"><img src="docs/screenshots/visualizers/text-wave.webp" alt="Pink punctuation marks forming a wave" width="100%"></a><br>
      <strong>Text wave</strong>
    </td>
  </tr>
</table>

Press **S** to browse live previews or **←** and **→** to cycle through styles. Use **F** for fullscreen, **L** for lyrics, **I** for track details and **O** for options. Each style remembers its own settings.

[Customize the visualizer](docs/FEATURES.md#sound-and-visuals) · [Preview tracks and credits](docs/SCREENSHOTS.md#recreating-these-setups)

## Keep your place across listening sessions

[![Now Playing with album art, a seekable waveform, playback history, a queued request and the next album track](docs/screenshots/queue.webp)](docs/SCREENSHOTS.md#queue)

**Play next** slips a request ahead of the rest of the album. **New queue** gives a different listening session its own place. Switch from a long mix to an album and come back without rebuilding either queue.

- **One library.** Search local folders, OpenSubsonic, Navidrome and Jellyfin together. Browse by folder or album artist, keep compilations together and choose between versions of a track. Toggle sources individually.
- **Fast controls.** Press **Ctrl+K** to search or jump to a page. Add a song to a playlist from its context menu and choose which source owns the playlist.
- **Smarter shuffle.** Space out artists and albums, give recent plays less weight and skip short or low-rated tracks. Check Mixes and Statistics to see what you keep coming back to.
- **Offline listening.** Download albums and playlists for a trip. Set a separate limit for the rolling playback cache and choose different streaming quality on Wi-Fi and metered connections.

## Build a playlist and tune the output

| Smart playlists | Equalizer and output |
| --- | --- |
| [![Fresh this month previews eight songs added in the last 30 days](docs/screenshots/smart-playlist.webp)](docs/screenshots/smart-playlist.webp) | [![Ten-band equalizer with the Loudness preset, crossfade, speed and pitch controls](docs/screenshots/equalizer.webp)](docs/screenshots/equalizer.webp) |
| Preview the matches as you add rules. Save a rolling month of new music, or combine rating and play count to hear favourites you’ve overlooked. | Choose a headphone preset or adjust ten bands yourself. Compare the curve with the original and keep a different sound for each output. |

Use **album ReplayGain** to preserve the volume changes between tracks, or **track ReplayGain** for a mixed playlist. Both use loudness tags when available. Set a crossfade, skip silence or trim a long intro without changing the audio file. Mix in rain, brown noise, vinyl crackle, café sounds, fire, wind, trains or waves at independent levels.

[Explore playlists and queue controls](docs/FEATURES.md#queues-playback-and-discovery) · [Sound and visualizer settings](docs/FEATURES.md#sound-and-visuals)

## Extend your library with plugins

[![Plugins settings showing Monster Siren Records, Spotify and YouTube Music with individual switches and permitted sites](docs/screenshots/plugins.webp)](docs/SCREENSHOTS.md#plugins)

On desktop and Android, open **Settings → Plugins**. Browse the public [E31n/Aurestia-Plugins catalog (v1.2.0)](https://github.com/E31n/Aurestia-Plugins/releases/tag/v1.2.0) or paste a GitHub repository URL and browse it. Switch on the plugin you want, review its author, ID and allowed sites, then choose **Install and enable** only if you trust the repository. The script runs immediately.

[How to install or publish plugins](docs/FEATURES.md#browse-plugins) · [Automatic updates](docs/FEATURES.md#automatic-plugin-updates) are optional and off by default.

The three plugins shown here are optional. Monster Siren Records adds a catalogue and lyrics. The Spotify plugin reads saved music and playlists and uses YouTube Music for playback. YouTube Music 1.1.0 can find regular videos as well as songs.

## Discord Rich Presence

<p align="center">
  <img src="docs/screenshots/discord.png" width="732" alt="Discord shows Listening to Aurestia, Bury the Light by Casey Edwards, cover art and progress at 6:50 of 9:40">
</p>

Enable this optional integration to show the song, artist, album and progress bar in Discord. Use Aurestia’s application ID or supply your own. Cover art uses a public image link when available. Local artwork stays on your device.

ListenBrainz and Last.fm scrobbling are separate opt-ins. **Offline only** disables external lookups and integrations while leaving configured music servers available. You can disable those sources too.

[Privacy and downloads](docs/FEATURES.md#downloads-privacy-and-integrations) · [Platform differences](docs/FEATURES.md#scope-of-the-first-release) · [Full screenshot gallery](docs/SCREENSHOTS.md)

## Build and contribute

See [Contributing](CONTRIBUTING.md) for local setup and pull requests. Report sensitive issues through the [security policy](SECURITY.md).

The shared engine is Rust. Desktop and web use GPUI, while Android uses Jetpack Compose and Media3. Start with the [architecture map](docs/ARCHITECTURE.md), [build environment](tools/README.md) and [release instructions](docs/RELEASING.md). See the [0.1.1 release notes](docs/releases/v0.1.1.md) for packaging details.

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

Aurestia is [GPL-3.0-only](LICENSE). Read the [third-party notices](NOTICE.md), [thank-you & credits](THANKS.md), [type and material credits](assets/skins/SOURCES.md) and [Solar icon credits](ui/au-ui-kit/icons/LICENSE.md). Linked artwork, imported animations and third-party material in screenshots belong to their respective rights holders. See [media credits and removal requests](docs/SCREENSHOTS.md#media-corrections-and-removal).

If you enjoy Aurestia, [support development on Ko-fi](https://ko-fi.com/thunderblaze).

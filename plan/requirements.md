# Requirements

Every feature from the owner's brief has one permanent ID. `plan.py check` fails when an ID has no task, or a task names an unknown ID.

Milestone = when it must work on desktop and web. Android catches up with M1 to M3 in M4, and gets later features one card after the desktop. Platforms: D desktop, W web, A Android.

## Library and sources

| ID | Requirement | M | On |
|---|---|---|---|
| R-LIB-01 | One library merged from local folders, OpenSubsonic/Navidrome and Jellyfin | M2 | D W A |
| R-LIB-02 | Switch each source on or off; its songs disappear and come back with likes and playlists intact | M2 | D W A |
| R-LIB-03 | Album-artist grouping; compilations stay one album | M1 | D W A |
| R-LIB-04 | Browse by folder tree | M1 | D W A |
| R-LIB-05 | Duplicates collapse into one entry that plays the best version, with a version picker | M2 | D W A |
| R-LIB-06 | Instant fuzzy search across every source | M1 | D W A |
| R-SRC-01 | Add a source with a built-in connection test | M2 | D W A |
| R-SRC-02 | External source plugins over HTTP; YouTube Music only that way, in its own repository | M2 | D W A |
| R-SRC-03 | First start asks: local music, server, or both | M2 | D W A |

## Playback and queue

| ID | Requirement | M | On |
|---|---|---|---|
| R-PLY-01 | True gapless playback | M1 | D W A |
| R-PLY-02 | Instant seeking while streaming; never waits for a full download | M2 | D W A |
| R-PLY-03 | Queue and position survive a restart | M1 | D W A |
| R-PLY-04 | Shuffle, repeat, play next | M1 | D W A |
| R-PLY-05 | Per-track start and end markers | M5 | D W A |
| R-PLY-06 | Optional skipping of silence | M5 | D W A |
| R-PLY-07 | Sleep timer, stop after this track | M5 | D W A |
| R-QUE-01 | Several independent queues, each with its own track, time, shuffle and speed | M3 | D W A |
| R-QUE-02 | Smart shuffle: whole albums, artist spacing, recently played less often, skip rules | M5 | D W A |
| R-NET-01 | Streaming quality follows the network (Wi-Fi or metered) | M2 | D W A |

## Sync, offline, scrobbling

| ID | Requirement | M | On |
|---|---|---|---|
| R-SYN-01 | Likes and ratings sync both ways with servers | M2 | D W A |
| R-SYN-02 | Playlists sync both ways with servers | M2 | D W A |
| R-SYN-03 | Scrobble to Navidrome, Jellyfin, ListenBrainz and Last.fm, also after being offline | M2 | D W A |
| R-OFF-01 | Download albums and playlists | M2 | D W A |
| R-OFF-02 | Automatic cache of recently played tracks with a size limit | M2 | D W A |
| R-OFF-03 | Downloaded files carry cover, tags and lyrics | M2 | D A |

## System integration

| ID | Requirement | M | On |
|---|---|---|---|
| R-OS-01 | Media keys and system player: SMTC, MPRIS, macOS Now Playing | M1 | D |
| R-OS-02 | Browser media controls | M2 | W |
| R-OS-03 | Android lock screen, notification and Bluetooth controls with background playback | M4 | A |
| R-OS-04 | Discord presence, tray, global hotkeys, mini player | M5 | D |
| R-CLI-01 | Control a running app from the command line | M6 | D |
| R-AUT-01 | Android Auto | M7 | A |

## Lyrics

| ID | Requirement | M | On |
|---|---|---|---|
| R-LYR-01 | Embedded tags → sidecar files → server → lrclib.net | M3 | D W A |
| R-LYR-02 | Synced lyrics; clicking a line seeks | M3 | D W A |
| R-LYR-03 | Word-by-word highlighting with spring motion and blur on inactive lines | M3 | D W A |
| R-LYR-04 | Furigana and romanisation for Japanese, Chinese and Korean | M3 | D W A |
| R-LYR-05 | Cached English translation | M3 | D W A |

## Lobby, themes, look

| ID | Requirement | M | On |
|---|---|---|---|
| R-HOM-01 | Lobby: tiles with live app data around a character on a scene | M3 | D W A |
| R-HOM-02 | Background, character and skin can be swapped independently | M3 | D W A |
| R-HOM-03 | Art from a pasted link (image, wiki page or Zerochan post), cached, with an offline fallback | M3 | D W A |
| R-HOM-04 | Layout editor: move, resize, add and remove tiles, for landscape and portrait | M3 | D W A |
| R-HOM-05 | Presets and shareable theme packs | M3 | D W A |
| R-HOM-06 | User-made widgets from blocks or sandboxed scripts, same widget on every platform | M3 | D W A |
| R-HOM-07 | Motion: pointer or gyro parallax, beat pulse, reduced-motion support | M3 | D W A |
| R-HOM-08 | Widgets can show any app data and trigger any app feature | M3 | D W A |
| R-HOM-09 | Every single tile has its own content, look and actions | M3 | D W A |
| R-HOM-10 | Widget builder in the app, without code. Built-in widgets can be copied and changed | M3 | D W A |
| R-HOM-11 | Living art: moving pictures for character and scene that react to touch and music | M3 | D W A |
| R-HOM-12 | A lobby full of life: moving emblems, ornament, particles, strings that follow the music | M3 | D W A |
| R-UI-01 | Colours follow the album cover; light, dark and true-black | M3 | D W A |
| R-UI-02 | Customisable Now Playing views | M3 | D W A |
| R-UI-03 | Ctrl+K command palette and keyboard shortcuts | M3 | D W |
| R-UI-04 | Frosted-glass surfaces | M3 | D W A |
| R-VIS-01 | Several visualisers, also fullscreen | M3 | D W A |
| R-NRD-01 | Stats for nerds: codec, bit depth, sample rate, bitrate, source | M1 | D W A |

## Sound

| ID | Requirement | M | On |
|---|---|---|---|
| R-DSP-01 | 10-band parametric EQ | M5 | D W A |
| R-DSP-02 | AutoEQ headphone presets | M5 | D W A |
| R-DSP-03 | ReplayGain by track or album | M1 | D W A |
| R-DSP-04 | Crossfade | M5 | D W A |
| R-DSP-05 | Speed 0.5 to 2.0 with pitch kept, and pitch shift in semitones | M5 | D W A |
| R-DSP-06 | Sound profile per output device, applied automatically | M5 | D A |
| R-AMB-01 | Ambient layer (rain, brown noise, vinyl, café) with its own volume | M5 | D W A |
| R-PRA-01 | Loop between two lyric lines or timestamps, with slow-down | M5 | D W A |
| R-BKM-01 | Bookmarks with notes inside tracks | M3 | D W A |

## Discovery

| ID | Requirement | M | On |
|---|---|---|---|
| R-SMT-01 | Rule-based smart playlists | M5 | D W A |
| R-SMT-02 | Automatic mixes such as Song Radio and Forgotten Favourites | M3 | D W A |
| R-DIS-01 | Vibe Radio from local audio analysis | M5 | D A |
| R-DIS-02 | Order a queue by BPM and key | M5 | D A |
| R-MIX-01 | Automix: beat-matched transitions | M7 | D |
| R-STA-01 | Listening statistics | M3 | D W A |

## Connected

| ID | Requirement | M | On |
|---|---|---|---|
| R-CON-01 | Cast to DLNA/UPnP and Chromecast | M6 | D A |
| R-CON-02 | Move the queue and position to another device, or control it remotely | M6 | D W A |
| R-CON-03 | Listen Together by link, nothing to install | M6 | D W A |
| R-CNV-01 | Looping video behind Now Playing, from the user's own files | M7 | D A |

## Quality

| ID | Requirement | M | On |
|---|---|---|---|
| R-Q-01 | One shared Rust core; swappable audio backend | M0 | D W A |
| R-Q-02 | Keyboard and screen-reader access; reduced motion | M3 | D W A |
| R-Q-03 | Meets the budgets in [quality](quality.md) | M3 | D W A |
| R-Q-04 | Private by default: no telemetry, every outside service listed and switchable | M2 | D W A |
| R-Q-05 | Installers for Windows, Linux and macOS, a web container, a signed Android build | M4 | D W A |
| R-Q-06 | All text translatable | M1 | D W A |

## Not planned

- Built-in YouTube, Spotify or Apple Music access. Scraping art or animated covers from those services.
- An iOS app. The core keeps it possible (UniFFI can emit Swift, GPUI has an experimental iOS backend).
- Accounts, a hosted service, or anything that needs our server. The relay is self-hosted.
- Video playback, podcasts as a separate section, tag editing in bulk.

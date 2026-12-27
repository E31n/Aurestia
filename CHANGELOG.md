# Changelog

All notable changes to Aurestia are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and Aurestia uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Every commit adds a meaningful entry under `## [Unreleased]`—including documentation and repository-policy changes—without empty headings or filler lines.

## [Unreleased]

### Added

- **Visualizers:** Added six new audio-reactive styles (18 total on desktop) and a grouped live preview chooser with keyboard navigation (`S` shortcut), plus expanded lobby tile visualizer options.
- **Library navigation & browsing:** Added Albums and Artists alongside Songs in main navigation, artist catalogue search before paging, grid search/sort/filter on Artists, album disc/track actions, and full artist song/release views.
- **Selection & playlists:** Added shared collection controls, ordered multi-selection across cover cards and album/artist song views, playlist source labeling, sync destination selection, and effective playlist source queries without loading every track.
- **Queue & statistics:** Added album and artist browsing in a roomier queue view, plus aligned date controls and responsive rankings and charts in Statistics.
- **Motion & appearance:** Added persistent, independent animation/motion settings and shared spring transitions across navigation, cover highlights, statistics tabs, and playback feedback, plus an installed interface font picker in Appearance.
- **Lyrics & lobby editing:** Added persistent lyric timing controls with a compact options panel, separate character and background editing in the lobby, and a shared offline waterfall background across themes and platforms.
- **Desktop settings & shortcuts:** Added global shortcut editing, mini-player size previews, confirmation-gated clearing of unused playback cache entries, and an About section with build details, version copying, and project links/credits.
- **Android bridge:** Added support for playlist source summaries and clearing unused playback cache.
- **Repository & contributor workflow:** Added `.github/PULL_REQUEST_TEMPLATE.md`, structured issue forms under `.github/ISSUE_TEMPLATE/` (bug report, feature request, setup/usage question, and documentation issue) with privacy checks, this `CHANGELOG.md`, and a changelog requirement in `AGENTS.md`.

### Changed

- Unified popovers, popup menus, filters, switches, and settings rows with more breathing room, giving Sound/equalizer controls the full row and fitting action menus cleanly in short and compact windows.
- Added a fixed selection column with stronger accent highlighting in Songs, placed cover-card selection checkboxes inside thumbnails, and aligned playlist submenus with adjacent track actions.
- Simplified lobby theme gallery previews to use built-in tile icons and refined lobby image-link editing.

### Fixed

- **Single-instance launch & Windows cleanup:** Fixed desktop handoff of opened files and focus to one player per user, bounding launch handoff and interrupting stalled pipe clients on shutdown.
- **Release packaging:** Repaired macOS polling and web, Android, and Arch packaging paths.
- **Playlist source safety:** Withheld incomplete source summaries from sharing, suspended server sync while another remote source is required, kept cross-server deletions local, and matched playable source labels.
- **Playback, cache & waveforms:** Enabled desktop waveform queries, retained cached peaks on failure, recovered missing waveforms, retried failed local reads without waiting for a stream, and kept cache entries discoverable until files are removed.
- **Queue & shortcuts:** Isolated missing tracks and regrouped after library edits, preserved grouped selection and scroll during metadata refreshes, composed shortcut edits while writes are pending, and fell back to confirmed bindings after stalled saves.
- **Lobby & rendering:** Retired previous scene artwork when replacements fail, displayed the initial fallback immediately, selected Skadi the Corrupting Heart E2 for Witching Hour, restored texture data when switching to the CPU renderer, preserved effect alpha on shared textures, kept tile reset visible while scrolling, and reserved space for taller dropdowns, volume thumbs, and transport controls.
- **Interaction & accessibility:** Connected library motion preferences, isolated icon hover feedback from built-in button handlers, respected keyboard range direction after cursor jumps, preserved range pick order, rejected stale cover pages, kept compact settings scrollbars clear of tabs, and gave player customization controls distinct accessibility IDs.
- **Build tooling:** Improved Windows tool discovery and switched to checkout-relative scratch paths.

### Performance

- Reduced retained lobby texture memory by releasing uploaded rig pixels, sharing repeated effect maps, skipping covered portraits, and mirroring rig frames in place.

### Documentation

- Updated the README and guides to showcase four animated lobbies, the Japanese lyrics tile, playback/lyrics/queue/plugin views, Discord Rich Presence, and all 18 visualizers with live previews and shortcuts.
- Documented portable toolchain and checkout-relative scratch directory setup for building from source.

### Tests

- Expanded unit, integration, rendering, and snapshot coverage for artist search serialization, playlist source routing, selection order, smart playlists, motion preferences, menu actions (light/dark), lobby texture retention, CPU fallback recovery, and shortcut editing.

## [0.1.0] - 2026-12-27

First preview release of Aurestia. See the [v0.1.0 release notes](docs/releases/v0.1.0.md) and [installation guide](docs/INSTALL.md) for packaging and platform details.

### Added

- **Cross-platform architecture:** Shared Rust engine (`au-contracts`, `au-engine`, `au-library`, `au-store`, `au-queue`, `au-net`) powering desktop (Windows, Linux, macOS via GPUI), web (GPUI/Wasm with audio worker and worklet), and Android (Jetpack Compose and Media3 via UniFFI).
- **Unified music library:** Combined local files/folders, OpenSubsonic, Navidrome, and Jellyfin sources with per-source toggles, album-artist grouping, folder browsing, version sheets for duplicate recordings, sortable columns, `Ctrl+K` command palette, Mixes, Statistics, optional library audio analysis, and rule-based smart playlists. No Aurestia account required.
- **Customizable lobby & themes:** 13 preset layouts (Signal, Snowline, Velvet, Harvest, Shelf, Night watch, Samizdat, Radiograph, Afterimage, Witching Hour, Orrery, Remnant, and Under the Flaming Dome), draggable/resizable tiles, custom widget builder, background overrides, reduced motion support, and an on-demand verified pack installer for user-provided Spine 3.8 character animations and Japanese IPADIC dictionary data.
- **Queues, playback & audio DSP:** Multiple named queues, **Play next**, undoable queue clearing, smart shuffle, technical playback readout, ten-band equalizer with headphone presets and per-output profiles, track/album ReplayGain, crossfade, silence skipping, speed/pitch controls, and an 8-channel ambient sound mixer.
- **Lyrics, bookmarks & practice mode:** Embedded lyrics, neighbouring LRC sidecars, server lyrics, and optional LRCLIB lookups with word/line timing, reading/romanization/translation layers, tenth-of-a-second offset adjustments, A–B looping with independent speed/pitch, non-destructive trim ranges, and timestamped bookmarks.
- **Desktop visualizers:** 12 audio-reactive visualizer styles on desktop with per-style settings, cover-derived palettes, and fullscreen controls.
- **Offline downloads & playback cache:** Explicit album/playlist downloads, separate Wi-Fi/metered streaming quality settings, and a bounded rolling playback cache.
- **Privacy & optional integrations:** **Offline only** mode (disables external lookups while leaving configured music servers reachable), opt-in ListenBrainz and Last.fm scrobbling separated by verified account, opt-in desktop Discord Rich Presence (without uploading local artwork), and optional HTTP source plugins displaying permitted contact domains.
- **Self-hosted relay & manual release tooling:** Optional `aurestia-relay` executable and deployment guide (`deploy/`) for hosting the web bundle and proxying configured sources, plus manual-only (`workflow_dispatch`) build workflows producing Windows portable ZIP, Linux tarball (with Arch AUR recipe), macOS arm64/x86_64 ad hoc signed app bundles, web Wasm bundle, Android APK (arm64-v8a and x86_64), and `SHA256SUMS`.
- **Licensing:** Released under `GPL-3.0-only` with third-party notices in `NOTICE.md`.

### Known Limitations

- Early preview release; back up existing profiles before testing and verify downloads against `SHA256SUMS`.
- Windows executables are unsigned and macOS app bundles are ad hoc signed without Apple notarization.
- Android streaming requires HTTPS; debug and release builds use different signing keys.
- The web relay has no built-in login and should stay bound to loopback unless protected by external access controls.
- Casting, device handoff, CLI control, and synchronized listening rooms are experimental or incomplete in this release.
- Third-party character animations, sample music, and the optional Japanese dictionary are not bundled in standard source or release archives; some portraits load from external links.

[Unreleased]: https://github.com/E31n/Aurestia/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/E31n/Aurestia/releases/tag/v0.1.0

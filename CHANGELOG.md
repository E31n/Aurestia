# Changelog

Aurestia follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- The website has guides for Navidrome and other Subsonic servers, Jellyfin, and synced lyrics with romaji and translation. They name the server versions, sign-in methods, API key fallback and platforms each feature needs, and the landing page links to them.
- **Share a lobby** as one `.aurx` file with everything it shows: its theme, widgets, pictures, character videos, animated skeletons and sounds from your computer. Import it on the Lobbies page or open the file with Aurestia, see in plain words what it may do, then keep or delete the file. Aurestia only reads files it has exported and refuses ones that were edited, damaged or contain anything a lobby does not use. This replaces `.aurepack`.
- **Choose the data folder.** The first start of an installed desktop app asks where to keep the library, downloads, lobbies, plugins and cached covers. **Settings → Downloads and storage → Data folder** moves them later, with all links to pictures and songs. An empty app can take over the library of an earlier installation.
- The Windows installer asks where to install the program, remembers the folder for updates and shows the artwork of Aurestia. Double-clicking an `.aurx` file opens it in Aurestia.
- Two new lobby themes from Arknights: Endfield. **Sanguine** shows Warfarin over black and crimson glass, with the tiles on the left. **Goldtassel** shows Namtch over a golden canyon with cream cards and turning suns. The art is linked from the official site, not bundled.
- **Add video…** in the desktop character picker accepts one transparent WebP, GIF or APNG, and touch and special clips are now optional. A new intro clip plays when the lobby opens and leads straight into the idle loop.
- Shared links to the website show a preview card with the landing page's record illustration. Each page also tells search engines its title, summary, place in the site and last change. Google Search Console can verify the website.

### Changed

- The Lobbies page shows each lobby as a card with a picture of its background and character, without tiny tiles, and the name below. Its actions appear beside the name when you point at a card.
- The desktop app shows its startup logo only when loading takes longer than half a second, and fills it quickly once everything is there.
- Android keeps its launch screen with the logo until the app and the lobby's pictures are ready, instead of switching to a white “Aurestia is opening” page.
- Lobby signs, particles and idle motion keep moving while the music is paused, as long as the window is visible. Reduced motion still stops them.
- Character videos are drawn from their own pixels instead of being resized first, so they look smoother in the lobby.
- The app, installer, tray, web app and website icons sit on a dark purple squircle, so the white logo no longer disappears on light backgrounds.

### Fixed

- The lobby editor and reduced motion show the character of your own video, standing still, instead of switching back to the character of the theme.
- A background you choose, or reset to the default, is no longer blurred because the theme blurs its own, as Signal does with the cover.
- Lobby cards cast a dark shadow in light mode too, instead of a white glow.
- Themes that were imported or copied show their own fonts and paper again on the desktop.
- The strip under the words on a cover is dark on dark lobby cards in light mode too, so the words stay readable.
- Transparent pictures in lobby widgets no longer get a light box behind them.
- Sanguine and Goldtassel no longer redraw their large character pictures in eight layers 30 times a second. They run smoothly and the pictures are sharper.
- A character's intro, opening sound and the tile entrance now start when the startup screen clears instead of playing unseen behind it.
- Android loads the last song as soon as the app opens, paused at its saved position, so Play no longer starts by downloading it.
- Lobby pictures, character videos and sounds picked from a folder on the computer load again instead of leaving the old character or the fallback in place.
- The installation guide covers the published `aurestia-bin` package instead of saying that the AUR has no listing.
- The features guide now links to Android script plugin imports as released rather than as an upcoming alpha.
- The fake test runtime no longer stalls when a test takes more than 128 steps in a row, which made lyrics and translation tests fail only in full workspace runs.
- Reference screenshots for the Lobbies page and widget picture tests now match the inset card layout and transparent widget backgrounds.
- The local check runner keeps the encoded environment out of error messages when shell setup fails.
- Local checks now preserve spaces, quotes and line breaks in Git filenames when selecting affected crates.
- The theme installer now checks catalog digests and byte counts before opening an archive, and rejects CDN credentials even when the username is empty.
- Theme, animation and dictionary pack builders now check both ZIP and expanded sizes against the installers' limits before saving an archive.
- The theme packager rejects linked assets, missing skin documents, layout name conflicts and paths that the installer cannot use. It stages complete archives before replacing the catalog so a failed build leaves the previous catalog intact.

## [0.1.1] - 2027-01-01

See the [release notes](docs/releases/v0.1.1.md) for platform highlights and upgrade instructions.

### Added

- Floating places the playback bar inside the frame. Lyrics and Visualizer artwork continues behind the bar while text and controls stay clear of it. Classic remains the default. The bar no longer applies a cover tint and includes Visualizer by default. Appearance starts with Single colour.
- Escape follows the focused popup even when a closed dropdown has focus and another window still has a menu open. Visualizer commands can use modified Tab keys without taking over Tab or Shift+Tab.
- Now Playing’s visualizer fills its panel up to the top edge. Practice puts A/B loop points, speed and pitch on a compact bar, with help available on hover.
- Live Bars, Mirror, Wave, Line and Fill can redraw at up to 60 Hz. Small widgets keep their lower cadence. Tips and Second layer start off, and Fade works even with one colour.
- Lyrics → Text style now controls size, weight, italics and spacing separately for original lines, readings, romanization and translation. Reset one layer or all four.
- On Songs, the page controls sit beside All songs and wrap above the list in narrow windows.
- The mouse Back and Forward buttons work over the fullscreen visualizer even when it covers the entire desktop frame.
- Saved shortcuts take priority over new defaults, including in visualizer hints. Practice ignores keys handled by other controls. Visualizer lyrics continue updating when a stream reports its duration late.
- Desktop pages share a rounded frame and default to Vibrant when no colour choice is saved. Escape backs out of open panels and utility pages one layer at a time. Fullscreen visualization skips the covered desktop, and lyric updates follow the next word or line.
- Ctrl+/ opens a dedicated shortcut editor with Normal and Vim presets. Custom assignments take priority. Space controls playback outside text entry and dialogs. L, Q and V switch Now Playing panels or open the corresponding pages elsewhere. Y toggles lyrics on the visualizer.
- Now Playing opens the visualizer beside the controls. The playback bar opens its dedicated page. Lyrics, queue and visualizer controls stay available when switching panels.
- The mini player remembers the last style you opened. Desktop settings distinguishes the selected style from an open window.
- Lyrics timing opens below its toolbar button with delay and speed sliders, fine adjustments and a reset for the current lyrics. Menus without blur use an opaque surface.
- Sources groups local folders and servers in one list with status, track counts and expandable library controls. Escape returns from each step of setup.
- Click the format text beneath the artist to open a compact Audio information popover above it. Details shows the output device, negotiated format and processing chain. The player keeps its layout and seek style, and the popover scrolls inside the window.
- Windows Setup now ships as a per-user MSI with a Start menu shortcut. The WinGet manifests use its version-specific product code and checksum. The portable player and relay remain separate ZIPs.
- AUR and WinGet have separate workflows for published stable releases and manual runs. Each verifies the selected release and prepares a preview until its own publishing credentials are configured.

### Changed

- Integrated the earlier Lobby design, local Spine support, playback fixes, visualizer and Audio Info work with the current player. The compact format popover, current presets and per-device controls remain in place.
- Aligned the stacked Favourites and Bookmarks shortcuts with their neighbours in Snowline, Signal, Velvet, Night Watch, Harvest and Shelf. Custom lobby layouts keep their saved positions.

- Bass notes occupy fewer adjacent visualizer bands on desktop and Android. The desktop analyzer uses one high-resolution transform and lets the display handle decay, so Ring and Halo recede between hits.
- Continuous desktop playback animations share a 30 Hz redraw schedule. Pulsing artwork keeps a stable texture size, and circular visualizers omit the duplicate corner cover.
- The desktop search box opens music search and shows its configured shortcut (Ctrl+F by default). Ctrl+K still opens the command palette. Lyrics points to Japanese dictionary setup when needed and disables unavailable layers without changing your preferences.
- The visualizer shows the server name only for direct playback. Transcoded and substituted streams keep a generic label even if you switch off Data Saver during a song.
- Android puts colour style and gradient choices in Settings → Appearance. The app uses those choices for accents and visualizers, and reads the previous player palette until you choose another.
- Packaged licence notices now include Android module credits, including the sympHH visualizer adaptations.
- On desktop, Settings > Appearance now applies Tonal, Vibrant, Expressive, Faithful or Mono across the app. The visualizer and previews share the global gradient choice and keep pale covers pale. Existing visualizer colour preferences carry over.
- Android and GPUI visualizers offer a drifting blurred backdrop and optional rotation that speeds up with the music. Ring follows a mirrored curve and Halo wraps the cover in six filled layers at 50 ms intervals. Both stay aligned with the artwork and fall back after a beat at the same speed across display refresh rates.
- Android’s Wave layers three traces and segmented Bars hold peaks for half a second. GPUI adds rounded Spokes, beat ripples in Dots and overlapping Ridges.
- Android’s music Lobby shows recent albums and tracks above a compact player. The artwork Lobby and its shortcut editor remain available. Library, artist, album, playlist, search and download screens now put artwork and playback actions together.
- Android’s Now Playing screen opens audio details from the format line and switches between playback, synchronized lyrics, the queue and a live visualizer. Practice loops, saved passages, speed and pitch controls are available from Lyrics.
- Android Mixes highlights the daily selection, listening stats chart time by period, and the equalizer supports direct band adjustments and remembers the curve when bypassed.
- WinGet now generates and validates the version, installer and English metadata manifests against Microsoft’s 1.28.0 schema.
- Updated repository instructions in `AGENTS.md` to reflect that `E31n/Aurestia` is now public while keeping visibility changes, releases and sharing owner-only decisions.

### Fixed

- Updated zgvariant and its derive crate to 2.1.0 for RUSTSEC-2026-0751. Compact Settings now has a Linux reference for its native scrollbars.
- The About and Shortcuts visual tests compare Linux window controls, scrollbars and platform labels against reviewed Linux renders.
- Script plugins now keep their local listening socket open across startup, preventing intermittent address conflicts when changing settings or restarting.
- Updated the desktop visual checks for album selection, the embedded visualizer and both sizes of the Sources page.
- Workspace checks now cover visualizer and plugin fixtures under strict linting and verify routing for plugin catalogs and source likes. Lyrics restart tests keep their simulated clock independent of the outer task scheduler.
- Linux CI installs native build dependencies and FFmpeg, opens a virtual audio output on headless runners and saves screenshot differences for review.
- The workflow check now requires both package jobs to depend on their stable-release guard.
- Reopening the trim editor now checks the decoder’s active cut even after you save different markers. Sleep timers also follow the loaded end until the song reloads.
- Updated the Linux D-Bus dependencies to patched versions of zbus and zvariant.
- Release checks recognize the approved stable-release hooks for AUR and WinGet while continuing to reject automatic builds and other publication triggers.
- Sleep countdowns use the full queue beyond the 50-song preview, respect known trims and show an unknown duration when an upcoming length is missing.
- A trim preview is unavailable until the song reloads if the new marker falls outside the saved cut. The control explains why.
- The sleep menu updates its countdown while open and accounts for playback speed when timing the end of a song or queue. It flags unknown durations instead of guessing.
- Restoring preferences now keeps the active output’s playback quality and updates the saved Wi-Fi and metered defaults independently.
- The trim editor offers a two-second preview at each marker. Previews wait for seeking to finish and stay inside the currently playable audio.
- Android reads the same visualizer defaults as desktop. Audio Info leaves the output rate unknown when Android reports only a list of supported rates.
- Windows file properties now identify the desktop player and its Cargo version. The proposed portable signing configuration follows the MSI packaging layout and leaves Authenticode disabled.
- The Lobby now sizes portraits to their on-screen height and reuses decoded frames for blur, reducing texture memory and temporary image copies.
- Lobby widgets share a 30 Hz playback clock. Elapsed time and line lyrics wake at display changes, ornaments rest on pause, and mixer controls skip unrelated position updates.
- Android dropdowns highlight the selected option and support keyboard navigation. Escape returns focus to the mini player, and keyboard controls can seek and reorder queue entries.
- Android refreshes the playhead after resuming and pauses if the active Bluetooth route disappears. Reconnecting the headset keeps playback paused.
- Keyboard navigation stays inside Lobby carousels and the editor, library rows and Visualiser controls. Closing Visualiser options returns focus, and remapped search shortcuts select the existing query.
- Desktop menus use opaque themed surfaces with a readable keyboard highlight. A compact dropdown now opens with its current option in view even on a short window.
- Library benchmarks check scrolling order, page latency and search on 50,000 generated songs. A Windows sampler records player CPU, memory and GPU use for comparisons.
- Regression tests cover rapid seeks and skips, output loss during network recovery, suspended playback, crash recovery with duplicate songs and Navidrome artwork privacy.
- Android now uses the same Songs and Visualiser labels across Library, Search and the player.
- The desktop sidebar remembers expanded labels. Narrow players move extra controls to More, playback text scales with the interface, and the visualizer avoids repeating artwork and song details above the bar.
- Upcoming lyrics and annotations keep their contrast on both platforms. Desktop users can browse lines without seeking. Android pauses automatic following during assistive scrolling and offers search when lyrics are missing.
- Desktop sliders, equalizer handles, tabs and buttons keep their navigation and activation keys. Open a queue entry’s menu with Shift+F10 to move it up or down without dragging.
- Android switches announce their labels and state together. Song menus remain visible beside durations, Library links directly to playlists and liked songs, and playback controls distinguish Like and Repeat states.
- Android follows the system theme and reduced-motion setting when requested. New palettes default to Vibrant, and bright accents stay legible on light surfaces.
- Cache limits and per-device sound settings now wait for saved preferences to load. Switching or forgetting an output no longer races with other quality changes.
- Discord Rich Presence uses the original public Monster Siren artwork even after a failed album search. It refreshes when a track gains artwork and keeps pending lookups through unrelated settings changes.
- Settings changed during startup now survive the initial load. Preferences backups keep valid sources, repair unusable display names and warn when a damaged source must be skipped.
- Logging resumes after temporary write failures and keeps archived logs intact when rotation retries. The log writer masks private fields across write boundaries and replaces lines over 5 MiB with a marker.
- The web client resolves a single compatible `getrandom` version for `ahash` and keeps the UI context available to the server library picker. Both build errors blocked the v0.1.0 web bundle.

## [0.1.0] - 2026-12-30

First stable release. See the [release notes](docs/releases/v0.1.0.md) for downloads and upgrade instructions.

### Added

- Android Settings → Plugins now remembers repositories, shows download progress and lets you review and install scripts without copying folders.
- Browse the official catalog or paste a GitHub repository in desktop Settings → Plugins. Review a plugin’s author, version and network access before switching it on.
- Plugin installs recheck the reviewed release, ZIP checksum and permissions before running a script. A different repository cannot take over an existing plugin ID or its saved settings.
- Public GitHub release catalogs can describe available plugins, their versions, and the network hosts each script requests. The app shares the same catalog format and installation status on desktop and Android.
- Paste plain text or timed LRC lyrics on Android, including offline. Manual search shows progress, remembers the last query for retries and lets you return to the current lyrics after a miss.
- Preview lyric text from 0.5× to 3× the root size on desktop and Android, toggle bold, italic and extra spacing, or restore the defaults. Settings backups include these preferences.
- Find a daily For you mix on desktop and Android. It rotates songs from your library, spaces out artists, makes room for unfamiliar music and learns from local plays, likes, ratings and skips. It works even without listening history.

### Changed

- Refresh the timing-panel reference image to show the active lyric reanchored below the timing controls.
- Android Search uses the shared text field palette, including focused text, cursor and icon colors.
- Updated the feature guide with daily mix behavior, offline lyric entry, text styling and desktop fullscreen shortcuts.
- Expand the Now Playing visualizer with its fullscreen button or F. Escape returns to the panel and preserves the previous window mode.
- Pace Android player and Lobby visualizers to the display, smooth the response between audio bursts and stop sampling when playback pauses or the app is in the background.
- Search LRCLIB and select a recording directly from the Android lyrics screen, even when there is no current lyric.
- Restore the original Arknights: Endfield waterfall and cherry blossom screenshot as the offline Lobby background.

### Fixed

- Catalog and plugin downloads now distinguish GitHub request limits, missing releases and temporary server failures, even when the error page is larger than the requested file.
- Keep a song’s queue menu open and targeted when playback advances and inserts a Played section.
- Use a full-height, keyboard-aware editor for Android lyric entry. Back cancels a removal without losing the draft.
- Android range bookmarks still start their loop when you leave Bookmarks while the song buffers.
- Leaving Now Playing with Back or the sidebar restores the window mode that was active before expanding the visualizer.
- Keep homepage, wiki and footer links under the GitHub Pages project path while preserving root-domain hosting.
- Reconcile live-search hearts on desktop and Android with local saved likes, including first-time source items, so failed writes do not leave the wrong action visible.
- Clear a previous loop before jumping to a timed lyric match on the same song. Android activates range bookmarks only after the intended song starts playing.
- Follow capped Android streams whose server omits the total size. Use a known provider length or read on until the server confirms the end.
- Bind desktop and Android lyric saves and removals to the intended track in the engine. A delayed edit cannot overwrite the next song or cancel its lyric lookup.
- Resume a paused song when choosing a timed search result or a Play request at a bookmark, without replacing the current queue.
- Keep the desktop Downloads list consistent as progress changes. Explain offline waits, hide invalid totals and let you remove failed or blocked versions from the context menu.
- Keep paused and failed downloads unchanged during automatic sync, avoid duplicate requests for overlapping collections and remember individual removals until you add the songs again.
- Android live song and video menus switch between Like and Unlike immediately. Known tracks refresh from the device library without repeating online searches.
- Start timed lyric search results at the matching line on Android and desktop, even when leaving Search immediately or loading a slow stream.
- Improve Android search typing, cursor placement and Back navigation. Clear stale selections and old indexed matches while refreshing, keep blank searches on Library and announce selection actions and counts.
- Refresh bookmarks after successful changes. Android saves the live playhead, opens other songs at the saved time and keeps the queue when jumping within the current song.
- Use Play next, Play and Remove on the intended queue entry after dragging or when a song appears twice. Previewing another queue keeps Undo visible and lets you copy a track into the active queue.
- Prevent a desktop lyrics dialog from applying edits or searches to the next song. Saving blank text leaves lyrics alone, and removal now asks for confirmation.
- Keep the current lyric anchored while resizing a paused desktop player. A two-line preview shows how active and inactive lyrics fit the column at your chosen size and spacing.
- Restore window mode and keyboard focus when closing the desktop visualizer or its style picker. The toolbar announces the active style and Escape dismisses controls before closing the panel.
- Improve Android streaming on servers that reject range requests or return limited chunks. Detect incomplete transfers and keep buffering, lock-screen metadata and playback events aligned through pause, retry and gapless transitions.
- Keep desktop Search hearts in sync across song, lyric and live results. A second click can undo a like, including from the context menu of a remote result.
- Keep existing lyrics and the selected version when pasted text contains only metadata or empty timestamps, or when saving fails.
- Show selectable LRCLIB matches even when automatic matching fails. Manual searches ignore the current album and can retry by title alone.
- Keep sidebar icons and playlist covers aligned while labels fade in and out.
- Open Now Playing from the entire highlighted song area. The heart still toggles favorites independently.
- Round all four corners of the Now Playing visualizer panel, including its artwork and overlays.
- Recover missing waveforms from completed streams in memory or on disk, including when buffering finishes during analysis.
- Clicking **Back to now** immediately returns to the current lyric without activating the line behind it.
- Report the actual desktop output stream rate so a device’s default rate cannot falsely label a track as resampled.

## [0.0.4] - 2026-12-30

### Added

- Exercise Android playback from a nested MediaStore entry and the script plugin lifecycle in a dedicated emulator test profile.
- Add contributor instructions and a private reporting guide, with a public request form that keeps sensitive details out of issues.
- Save or forget a device-local GitHub token for private plugin releases. The token is kept outside plugin settings and portable backups.
- Opt into automatic updates for verified official script plugins on desktop and Android. Checks are off by default. Updates that request additional network hosts require manual review.
- Play original Android audio files without copying them. Index all shared device audio or select one or more folders, including subfolders, and edit the selection later.
- Remove a disabled Android plugin’s imported files and import a corrected copy without clearing the app’s data.
- Import script plugin folders on Android, review requested network hosts and enable plugins individually in Settings.
- Show regular YouTube videos alongside songs in search results and group them under Videos in the source view. Automatic song matching stays music-only.
- Search shows indexed matches immediately and waits 300 ms after typing stops before querying live sources. Clearing the search cancels pending requests.
- Back up and restore portable settings and sources from Downloads and storage on desktop and Android. Review the changes before importing. Desktop can also save a separate SQLite archive.
- Choose music libraries per Subsonic or Jellyfin source, read available artist biographies and opt into live server playback updates separately from completed listens.
- Adjust the speed of drifting lyrics independently of playback. Desktop Now Playing can stack artwork above the controls, show a visualiser panel and display audio path details. Add Recently liked and New releases to the Lobby.
- Mix supported surround recordings down to stereo, including AAC-LC through 5.1. Set a separate loudness adjustment for songs without ReplayGain tags.

- Choose local or online lyrics during playback. Settings can prefer online matches automatically, or you can search manually while using lyrics from a file.
- Data Saver can request a lower bitrate recording through the YouTube Music plugin. It checks the title, artist and duration and falls back to the original source.
- Slow streams show download progress and resume when the whole song is ready. The desktop player uses the selected playback cache.
- Hide playlist counts and album artists in Settings under Appearance. The Visualiser shortcut now appears by default in Now Playing.
- Choose RAM or disk for streamed songs in desktop Downloads and storage settings. The playback cache follows the previous, current and next songs within the cache limit. Offline downloads stay on disk.
- Contributors can compare the system allocator and mimalloc on Windows and Linux during library imports, page reads and audio processing. The benchmark runs separately from the player.

### Changed

- Supply version-specific notices for dependencies that omit license files from their published crates, including LLVM exceptions and upstream credits.
- Ignore local signing keys, mobile packages and release output to keep them out of source commits.
- Update the download guide and site for the Windows and Android alpha, including plugin permissions, media credits and platform-specific release links.
- Ship a new original waterfall background, document third-party media and provide a route for credit corrections and removal requests.
- Exclude maintainer-specific orchestration settings and instructions from source archives.
- Include the patched AAC decoder’s license, component notices and available dependency license texts in release packages. Android Settings now has a searchable offline reader.
- Rename the lobby mockup’s modified Saira font subset and include the full Open Font License beside the mockup.
- Android’s mini-player sits in a rounded pill above navigation, with a progress ring around the artwork.
- The dependency checker now distinguishes development-only dependencies for the allocator benchmark. Runtime builds keep the existing library boundaries.

- Desktop playback resumes an unfinished song at the saved position after sources and settings load.
- Activating a Japanese dictionary for the first time enables romanization and hides furigana unless you already chose your lyrics layers.
- The idle visualizer shows the Aurestia mark by default. On Windows, Lightweight tray mode also defaults to on. Its help text explains how Windows can free up RAM without changing your song cache setting. Both options can be turned off.

### Fixed

- Update both Linux zbus dependency lines to 5.19.1 and 6.9.0 so unknown headers no longer interrupt D-Bus communication ([RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724.html)).
- Removing an Android plugin clears its active and pending updates so reimporting starts with the files you chose.
- Keep the working plugin after an update fails to load and accept a corrected ZIP with the same version. Remember inspected releases to avoid downloading unchanged files every day.
- Correcting the GitHub token lets plugin updates retry immediately instead of waiting for the previous daily check to expire.
- Keep Android folder access when a slow source update finishes after the picker stops waiting.
- Keep distinct untagged Android recordings with the same filename separate and retry unreadable metadata on the next scan.
- Android only confirms saved credentials after a manual source edit, avoiding notifications when plugins reconnect.
- Switching off a plugin while it starts also disables its source, even if its first connection was already queued.
- Stop plugin workers when Aurestia exits, even if a plugin was starting or reloading during shutdown.
- Keep video results when searching a plugin added by address, including on Android.
- Stop After Current removes any song queued by autoplay. Subsonic scans follow short pages to an empty result, including on servers with low page limits.
- Lobby bookmarks open the saved song at the exact timestamp. Jumping within the current song keeps the queue intact.
- Selected styles in Customise keep their highlight when hovered.
- Fullscreen visualizer tools sit to the right of centered playback controls on wide screens. They stack above playback when space is tight.
- Desktop updates distinguish a repository with only pre-releases from a connection or access problem. Open the releases page from About to install a preview manually.
- Japanese romanization keeps ASCII punctuation in place without pronouncing it or shifting furigana. Kana-only lyrics also retain particle readings next to punctuation.
- Android playback handles empty audio buffers without failing every song. Media3 uses authenticated, seekable streams and reports connection, sign-in, permission and output errors separately. Source failures keep the current queue entry available for retry, including when a server returns an error document instead of audio.
- Import a folder or selected audio files into private storage on Android. Re-importing updates the same source, and incomplete transfers preserve the previous files. Server setup now waits for an explicit connection test and requests local network access on Android 17.
- The phone Lobby keeps the scene and clock, six editable shortcuts and one mini-player above navigation. Tablets keep their widget layouts. Customize Lobby includes preset and appearance controls with undo and redo.
- Android keeps search text visible when the keyboard opens. The bottom bar groups secondary destinations under Tools, and page changes slide in the direction of travel.
- The Android audio processor applies EQ, ReplayGain, balance and mono to PCM16. Unsupported automatic mixing and fade controls are hidden.
- Opening the Android library shows progress and a retry action. The Android bridge now includes playlist artwork, dictionary actions and duration hints from the shared engine.

## [0.0.3] - 2026-12-28

### Added

- Windows users can enable Lightweight tray mode in Playback settings. After 30 seconds in the tray, Aurestia asks Windows once to reduce resident memory. Restoring the window may take longer.
- Covers stay cached on disk by default. Enable Keep recent covers in memory in Downloads and storage for quicker scrolling back. Clear the playback cache directly from Downloads, even when there are no saved songs.
- Press Play on an empty queue to start random library playback. Autoplay skips tracks already in the queue and is on by default. Turn it off in the queue or Playback settings. Empty extra queues can be removed.
- Use Play Next or Remove on a queue row. Play Next moves that occurrence within the active queue, or adds a track from a different queue without switching queues.
- Preview an interface font size from 8 to 24 px. Font and language selectors align, the settings sidebar has its own background and storage settings show playback cache usage.
- Adjust Album art blur in Settings → Appearance for Now Playing, Lyrics and the visualizer. It defaults to 67% of the previous strength. Set it to 100% to restore the original blur.
- Choose Gradient or Single colour in the visualizer or Settings → Appearance. Both controls update playback bars, waveforms, buttons, sliders and selection highlights together. My colour starts with the wiki’s light or dark accent.
- For kanji readings, download and activate a dictionary directly from Lyrics. Settings shows each dictionary’s size, status, progress and available actions.
- Compare all 18 visualizer styles in the [README gallery](README.md#see-the-sound) and open any preview at full size.
- Set a playlist image, use the first song or build an automatic four-cover grid. Right-click playlists in the expanded or collapsed sidebar for playlist actions.
- Choose Standard, Tiny or Artwork from clickable previews with dimensions and an active checkmark. Artwork shows the full cover, song details, playback controls and elapsed time. Click the timeline to seek or double-click the background to reopen the main window.
- Show an optional Aurestia watermark when the visualizer is idle. In fullscreen, play, pause, skip and seek from the visualizer and choose whether playback controls stay visible.
- Open Settings from the titlebar or Lyrics and Queue from the playback bar. Click the same button again to return to your previous page. Packaged desktop builds show update status there and offer Restart to update when a verified download is ready.

### Changed

- After two streaming stalls within one second, playback waits five seconds for the stream to refill. A single stall resumes as soon as audio is ready. Pausing, seeking or changing tracks cancels the wait.
- Fullscreen playback controls stay centered. The visualizer keeps its natural baseline above the watermark and reserves a row for each enabled lyric layer, even during instrumental gaps. Styles and cover art transition smoothly, and live previews share audio analysis.
- Hover over the current song to highlight its cover, details and heart together. The playback bar slides out for the lobby and Now Playing and returns on navigation.

### Fixed

- Windows release builds of the desktop player open without a console window. Debug builds and the standalone relay keep their terminal.
- Animated Lobby characters use smaller graphics buffers and upload textures in batches while keeping the original resolution.
- Album backgrounds reuse identical textures and skip unnecessary image buffers, especially with blur turned off.
- When the library cannot open, the desktop now points to version compatibility, free space and folder access instead of describing a missing feature.
- Hiding the main window releases the Lobby scene, widgets, album backdrops and unused artwork. Playback, navigation, pending imports, unfinished edits and the mini player stay available. Windows can reclaim unused heap pages after closing to the tray.
- Lobby carousels advance one card per wheel burst or swipe, even if you pause with your fingers on the trackpad. Manual scrolling stops at either end. Automatic rotation still loops. Pressing Space no longer outlines the character outside the editor.
- Retry missing artwork when a song starts, including while Lyrics is open and when the first lookup failed during buffering. Recovered artwork updates the cover, backdrop and automatic accent without changing a custom colour.
- Recover missing end times and seek controls from track and container timing, including WebM and MP4. Finite HTTP duration estimates stay provisional, and skipping to a preloaded track retains its measured length.
- Single-click a song on an album or artist page to select it. Double-click or press Enter to play it. Right-click selects the target song and keeps an existing group when you click inside it. Playlist actions apply to the selected songs together.
- Romanization follows the same preference in Lyrics and Settings. Japanese lyrics retain supplied readings and can show kana in Latin letters offline. Manual lookups show progress and distinguish unsuccessful searches.
- Floating mini players use transparent corners and a lighter frame on Windows. The artwork widget follows the app colours and keeps its controls visible while you move the pointer onto them.
- Right-clicking the current cover, title or artist opens song actions. Long menu labels fit the available width with a middle ellipsis, preserving playlist source names. Checkmarks stay clear of the scrollbar.
- Expanded sidebar icons and labels line up on the left. In both sidebars, a new selection takes the accent immediately and the previous highlight fades directly into the page. Settings search has a darker fill and sidebar dividers disappear at zero contrast.

## [0.0.2] - 2026-12-28

Second pre-release. See the [release notes](docs/releases/v0.0.2.md) for upgrade instructions and known limitations.

### Added

- Choose a per-user Windows installer, a portable ZIP that stores your profile beside the player, or a standalone relay ZIP. Both player packages use the portable archive for updates. Release packages now include attribution notices from the source tree.
- Choose IPADIC or SudachiDict for Japanese readings and search on desktop. Install, switch or remove dictionaries in Settings, or turn readings off.
- Manual LRCLIB searches also find English versions. On narrow screens the lyrics controls wrap below the title.
- Browse Subsonic and Jellyfin artist portraits and collages for joint credits. The cover cache checks images before storing them and removes unused artwork after sources sync.
- Explore the new documentation site, preview lobby themes and visualizers, and find project credits in `THANKS.md` from the README and site.
- Large song, album, artist and playlist views now have page controls every 1,000 entries. Selections stay on the current page, and playing a song continues in the full result order.
- Packaged desktop players check for signed updates and install on quit or restart without replacing profiles or the standalone relay. Settings → About includes accessible controls for manual checks, automatic downloads and optional GitHub CLI access for private releases. Offline-only mode pauses checks.

### Changed

- Contributors ask once before testing a task and batch relevant tests to avoid unnecessary reruns.
- Ring, Spokes and Halo share a Rotation switch, off by default. Visualizers leave room for the current lyric line and its visible readings and translation.
- Use the same approved local configuration for coordination, development and review. Remote execution remains disabled.
- Maintainers can deploy the documentation site to GitHub Pages manually. The test, web and configuration workflows skip unrelated directories.
- The visualizer keeps song details at the top left in windowed and fullscreen views. Choose a blurred cover or plain background and enjoy smoother waveforms and curves.

### Fixed

- The installation guides identify the combined Windows ZIP from the first preview and explain the separate downloads in v0.0.2.
- Album and artist titles now adjust selection when holding Ctrl/Command or Shift or while multiple items are selected, and plain-clicking a selected item during multi-selection narrows the selection to that item instead of navigating.
- Web releases and the web container encode the bundled background as full-resolution WebP to keep the initial download within 12 MB. The build reports missing FFmpeg or libwebp support directly.
- Android release builds let Cargo create its own temporary target directory so it can safely clean up between stages. UniFFI metadata stays within the workspace and R8 handles JNA's desktop-only references.
- Maintainers can verify a single release build on `develop` without creating a tag or uploading release artifacts.

## [0.0.1] - 2026-12-27

First pre-release. The original binaries and filenames still use 0.1.0. Its source is retained under v0.0.1 and archive/v0.1.0-alpha. See the [release notes](docs/releases/v0.0.1.md) and [installation guide](docs/INSTALL.md).

### Library and playback

- Browse local folders, OpenSubsonic, Navidrome and Jellyfin through one library. Group compilations by album artist and filter the artist catalogue by name, releases or song count.
- Select songs, albums, artists and playlists in order. Sort and filter album tracks, explore guest appearances and play individual discs. Android and Rust share the artist search filter.
- Save separate queues, build smart playlists, set bookmarks and loop passages for practice.
- See the source and sync status of mixed playlists. Keep multi-server playlists local and share eligible single-server playlists.
- Download music for offline playback, set streaming quality by network and clear unused playback cache separately from saved downloads.

### Desktop experience

- Customize 13 lobby themes with rearrangeable tiles, widgets and independent character and background controls. A bundled waterfall scene provides an offline fallback.
- Display synchronized lyrics, romanization and translation where available. Adjust timing without closing the lyrics panel.
- Choose from 18 visualizers, use a waveform seek bar, mix ambient sounds and save equalizer settings by output device.
- Edit global shortcuts, switch mini-player layouts, choose a font and adjust 16 animation categories. System reduced motion takes priority.
- Explore recent listening, rankings, streaks and activity by day and hour. Enable scrobbling or Discord Rich Presence individually.
- Route newly opened files to the running desktop player. Release uploaded animation pixels and reuse shared textures to reduce lobby memory usage.

### Distribution and contribution

- Package Windows, Linux, Apple silicon and Intel macOS builds, a self-hosted web client and a locally signed Android APK. Generate an Arch package recipe from the Linux archive.
- Include direct platform download links and checksums in release notes. Keep signing credentials outside the repository.
- Add a pull request checklist and issue forms for bugs, feature requests, documentation and support. Require a changelog update with every commit.

### Known limitations

- Windows builds are unsigned. macOS bundles are ad hoc signed without notarization. Android streaming requires HTTPS.
- Desktop, web and Android feature sets differ. Casting, handoff and listening rooms remain experimental.
- The relay needs external access controls for exposure beyond loopback. Third-party animation packs, music and the optional Japanese dictionary are excluded from standard builds.

[Unreleased]: https://github.com/E31n/Aurestia/compare/v0.1.0...develop
[0.1.0]: https://github.com/E31n/Aurestia/releases/tag/v0.1.0
[0.0.4]: https://github.com/E31n/Aurestia/releases/tag/v0.0.4
[0.0.3]: https://github.com/E31n/Aurestia/releases/tag/v0.0.3
[0.0.2]: https://github.com/E31n/Aurestia/releases/tag/v0.0.2
[0.0.1]: https://github.com/E31n/Aurestia/releases/tag/v0.0.1

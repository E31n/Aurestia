# Listening with Aurestia

[Overview](../README.md) · [Install](INSTALL.md) · [Screenshots](SCREENSHOTS.md) · [Architecture](ARCHITECTURE.md)

This guide follows the desktop interface in [v0.1.1 stable](releases/v0.1.1.md). Android has its own Compose screens and Media3 playback. Browser storage, filesystem access and audio controls depend on the browser. A feature in the shared engine does not guarantee the same controls on all three clients.

## Desktop controls

- In **Sources**, choose which music libraries to include on each Jellyfin or Subsonic server. All libraries are included by default. Subsonic needs music folder filtering support. Open **Biography** on an artist page to request text from the server.
- In **Scrobbling**, turn on **Share playback status with music servers** to report the current track, position, pauses and stops. It starts off. Offline-only mode disables live reporting. Completed listens use the existing separate mechanism.
- In Now Playing, open **More → Audio information** for the recording, output and active sound settings. The desktop mixer also exposes the latest ReplayGain and limiter levels. Choose **Visualiser panel** to keep the controls beside the visualiser, or **Customise** to stack the artwork above them.
- **Recently liked** orders tracks by the time you liked them. **New releases** uses album years from your library. Add these widgets to a desktop Lobby through the editor.
- **Sound** lets you adjust untagged tracks by up to 15 dB in either direction while ReplayGain is enabled. It defaults to 0 dB. The desktop decoder mixes labeled surround speakers into stereo, including center vocals and excluding the dedicated bass channel. AAC-LC supports standard 3.0, 4.0, 5.0 and 5.1 configurations.

- Open Settings in the titlebar. Packaged desktop builds show update status there. Choose **Restart to update** after the download is ready. In **Appearance**, drag the font size from 8 to 24 px. Reset it to 14 px without changing the font family or window zoom.
- Choose **Gradient** or **Single colour** in Appearance or the visualizer options. The two controls stay in sync.
- Hover over the current song in the player bar to highlight its artwork, details and heart. The bar slides out on the lobby and Now Playing screens.
- Click an album or artist song once to select it. Double-click or press Enter to play. Right-click the playing cover, title or artist for song actions.
- Right-click an editable playlist in either sidebar layout and open **Playlist cover**. Choose a local file, the first song, or Automatic. Automatic uses a four-tile grid when there are at least four songs and the first cover otherwise. The choice stays on this device.
- **Autoplay from library** is on by default. Press Play on an empty queue to draw a random song. The player skips tracks already in that queue and stops when none remain. Switch it off in the queue or Playback settings. Remove an empty queue when another queue exists.
- Open **Settings → Desktop → Mini player** for the Standard, Tiny and Artwork layouts. Double-click the background or song text to bring back the main window. The buttons and timeline keep their own actions.
- The lyrics menu and Settings share the Romanization preference. A line needs a reading to display romanized text.

## Build a lobby

Open **Lobby** and select the sliders in the control strip. The edit toolbar lets you add a tile, choose a theme, change the background, undo an edit and finish. Editing a built-in layout creates a personal copy. Return to the original theme if you want to start again.

- **Layout.** Drag tiles into position and resize them. Arrange the clock, playback controls, queue, recent albums, favourites, playlists and shortcuts around the space you want to leave open. Check the layout at the window size you actually use.
- **Widgets.** Start from a tile in the picker or open the widget builder. Combine text, pictures, controls, rows, columns, plots and playback information. Bind each block to a value or action, then preview the result. A useful first widget pairs a cover and track title with a play button.
- **Themes.** Try Signal for a palette that follows the cover. The other presets are Snowline, Velvet, Harvest, Shelf, Night watch, Samizdat, Radiograph, Afterimage, Witching Hour, Orrery, Remnant, Under the Flaming Dome, Sanguine and Goldtassel. The last two show Warfarin and Namtch from Arknights: Endfield. The presets include layout and typography. A linked portrait may need a network connection. Every theme can override the bundled waterfall background. If the chosen image is missing or unreadable, the waterfall scene is available offline.
- **Characters.** Select the portrait to adjust its size, position or orientation, or remove it. The picker accepts a local file or link. On desktop, choose **Add video…** in the character picker to play a transparent animated WebP, GIF or APNG in place of the still. Pick one file for a loop, or files named `idle`, `intro`, `touch` and `special` from one folder. Only `idle` is required. The intro plays when the lobby opens, touch on a tap and special on a hold. Each video can have up to 600 frames, 2048 pixels on its longer side and 32 MB. The background must already be transparent, and MP4 is not supported. Desktop supports compatible Spine 3.8 skeleton, atlas and texture packs. Backdrops and particles depend on the supplied layers. The L2D label here refers to these animations. Cubism model files are a different format.
- **Sharing.** Open **Lobbies** and choose the share button of a lobby to save it as a `.aurx` file. The file contains the theme, its widgets and every picture, video, sound and skeleton from your computer that the lobby uses. Pictures behind a link stay links. To install one, choose **Import** on the same page or open the file with Aurestia. You see what it contains and choose what it may do. Afterwards you can delete the `.aurx` file, since Aurestia keeps its own copy. Only files exported by Aurestia are accepted. The lock protects against damaged and edited files. It does not prove who made a lobby, so share and install with the usual care.
- **Optional content.** If a matching catalog ships alongside the executable, the theme card offers an install button with the compressed size. Browsing does not download the animation library. Installed packs stay in the profile and can be reused offline. The standard source and release archives exclude third-party character models. See [pack preparation](../tools/README.md#desktop-animation-and-dictionary-packs).
- **Comfort.** Use Appearance to change contrast, colour mode, accent or font. Open **Settings → Animations** to adjust individual effects or turn them all off. The master switch preserves the individual choices.

## Bring in music

Open a file directly, add a music folder, or enter the address and credentials of a Navidrome, OpenSubsonic or Jellyfin server under **Sources**. Test the connection before saving it. Use **Both** during setup if your library spans a local collection and a server.

A source owns its files and remote IDs. Temporarily disable it when you want to leave it out of the library. A server's permissions determine whether Aurestia can write favourites and playlists. Adding music to the library does not transfer ownership or give another server access to it.

**Songs** exposes sortable columns for title, artist, album, duration, date added, plays, rating and likes. Browse folders if you already organize your files by directory. Album artist grouping keeps a compilation together even when the track artists differ. When the library groups several recordings together, the version sheet lets you inspect their sources before choosing a copy.

Press **Ctrl+F** to find music, **Ctrl+K** to open commands or **Ctrl+/** to edit shortcuts. Use the song context menu for queue and playlist actions. For a new playlist, choose a destination first. Check the source next to an existing playlist before editing it.

### Music access on Android

In **Sources → Add source → On this phone**, choose **All device audio** for audio Android has indexed on shared storage, including mounted SD cards. To limit the library to particular folders, choose **Choose one folder** or **Choose multiple folders**. Pick folders one at a time, then tap **Save** for a multi-folder selection. Android may require a subfolder instead of the storage or Downloads root.

Aurestia scans subfolders in the background and plays the original files. **Edit** changes the current selection. **Scan again** picks up changes without restarting. If a folder becomes inaccessible, reconnect the storage or grant access again in **Edit**. Switching to folders limits what Aurestia scans. You can revoke a previous device-wide audio permission in Android settings.

Existing private imports stay in place. **Import files** remains available when you want separate private copies.

### Browse plugins

1. On desktop or Android, go online and open **Settings → Plugins**.
2. Choose **Official · E31n/Aurestia-Plugins** on desktop or **Browse official plugins** on Android. The [public E31n/Aurestia-Plugins catalog (v1.2.0)](https://github.com/E31n/Aurestia-Plugins/releases/tag/v1.2.0) needs no token. For another catalog, paste a GitHub repository URL such as `https://github.com/owner/repo` or enter `owner/repo`, then choose **Browse** on desktop or **Browse repository** on Android.
3. Switch on a plugin to open the trust prompt. Check the repository, author, ID, version and allowed network hosts. A script can send searches and playback requests to those hosts and reuse credentials saved for its ID.
4. Choose **Install and enable** only if you trust the source. The script starts immediately. Manage it under **Installed plugins**.

If the catalog is missing, check the repository’s latest stable release for `aurestia.plugin` and the individual ZIP files. To install a local plugin on desktop, copy its directory into the plugin folder, select **Look again** and review the allowed sites before enabling it.

### Publish a plugin catalog

Attach `aurestia.plugin` and each individual plugin ZIP as assets of the **same latest stable GitHub release**. The app reads release assets, so committing these files alone won’t make them available. The [public catalog.py script](https://github.com/E31n/Aurestia-Plugins/blob/v1.2.0/catalog.py) generates the files from `plugins/<id>/` folders. In a checkout of the plugin repository, run `python catalog.py 1.2.0 --out dist` with your release version.

- Use a UTF-8 JSON object with `schemaVersion` set to the number `1`, a `version` string such as `"1.2.0"` and a `plugins` array.
- Each entry requires `id`, `title`, `version`, `author`, `description`, `hosts`, `asset` and `sha256`. Use an array of allowed network hosts for `hosts`. Match the metadata and permissions in the packaged manifest. Set `asset` to the ZIP filename and `sha256` to the SHA-256 digest of that ZIP in 64 lowercase hexadecimal characters.
- Each ZIP contains exactly `<id>/plugin.json` and `<id>/main.js`. Replace `<id>` with the plugin ID.

### Script plugins on Android

Extract a plugin ZIP into its own folder. In **Settings → Plugins → Import plugin folder**, select the folder containing `plugin.json` and the script it names, usually `main.js`. Review the plugin ID, version and requested network hosts before importing. Turn on the plugin to start it and add its source. Search-only sources appear under **Search → Sources**.

The app stores a private copy of those two files. You can move or delete the extracted folder afterward. Imports reject duplicate IDs, desktop programs and scripts larger than 2 MiB. To connect to an already running plugin server, use **Sources → Plugin address**.

To replace a broken import, turn it off and choose **Remove plugin files**. This clears the script, manifest and cached updates. It keeps the disabled source, library entries, settings and credentials. Only reinstall from a trusted author because a script using the same ID can use those saved credentials after you enable it.

### Automatic plugin updates

On desktop and Android, **Settings → Plugins → Update official plugins automatically** starts off. When enabled, Aurestia checks the latest stable release of **E31n/Aurestia-Plugins** at startup or when you opt in, then daily while the app stays open. Offline-only mode pauses checks.

For private releases, enter a fine-grained GitHub token with read-only **Contents** access to that repository on each device. The account must already have access. The updater saves it in the device credential store, separately from plugin settings and portable backups. You can forget the token even after turning off updates.

Aurestia recognizes specific official script versions by their file hashes. It leaves custom scripts, modified installations and executable plugins alone. A newer version must match the plugin ID, author, settings and setup page, stay within the approved network hosts, and match the release asset’s SHA-256 digest. An update that needs wider access requires manual installation.

Restart Aurestia to use a downloaded update. A disabled plugin stays off until you enable it. The updater keeps the original installation and only switches to the updated script after the sandbox loads it successfully. Turning off automatic updates stops future checks and activation of pending downloads. It keeps the active version.

## Queues, playback and discovery

Open the queue beside Now Playing. Played tracks, the current song, explicit requests and the remainder of an album or playlist appear in separate groups. Use **Play next** for a request that should interrupt the album order. Use **New queue** to start a second listening session without clearing the first. Switch back to resume it. Clearing a queue offers undo.

- Change shuffle and repeat from the transport. Smart shuffle settings let you space out artists and albums, reduce the weight of recent plays, and skip short or low-rated tracks.
- Use the seek bar to jump through a track. Seeking remotely depends on the server's range and transcoding support. Set the arrow-key seek step in Playback.
- Open the technical readout to inspect the available codec, bitrate, sample rate, bit depth, output rate, buffering and transcoding information. Missing metadata stays unknown.
- In **Mixes**, open **For you** for up to 24 songs from your library. The selection rotates with your local date and adapts to plays, skips, likes and ratings on this device. It leaves room for unfamiliar music and tries to avoid repeating an artist within four songs. With a new library, it starts with a rotating sample.
- The Statistics view summarizes listening history. Enable library analysis when you want features based on tempo, musical key or similarity. A first analysis can consume CPU and takes time on a large collection.
- A **smart playlist** stores rules. For example, match a genre, require four stars or more, sort by least played and limit the result to 30 tracks. Preview the matches before saving. Tempo and key rules omit tracks whose values are unknown.

On desktop, reopening Aurestia resumes an unfinished song at its saved position, even if you paused before closing. A queue with no current song or a position of zero stays silent. On Android the song stays paused. Aurestia loads it when the app opens, so Play starts without a new download.

In **Settings → Appearance**, turn off **Show sidebar details** to hide playlist song counts and album artists. Now Playing shows the Visualiser shortcut by default. Change it under **More → Customise**.

## Lyrics, bookmarks and practice

Use **Adjust timing** to shift all the lines by a fixed delay or change how quickly lyrics progress when they gradually drift. Reset restores the source timestamps. Adjustments are remembered for each version and leave audio playback speed unchanged.

Aurestia uses embedded lyrics or a neighbouring LRC file first. A sidecar for `Butterflies.mp3` should be named `Butterflies.lrc`. When local lyrics are missing, Aurestia can ask the music server and LRCLIB if allowed under Privacy.

Turn on **Settings → Lyrics → Prefer online lyrics** to look online even when the file has lyrics. Local lyrics stay visible while Aurestia looks for a match. Use **Search online for lyrics** to search by artist and title yourself. When both versions are available, choose **Local** or **Online** for this play. The lyrics menu lists individual matches and lets you paste your own text.

Manual searches on desktop and Android use LRCLIB. The search tries the artist and title, then the title alone if there are no usable results. Pick the recording you want from the list. Automatic lookup still checks the artist, title and available duration. Lyrics posted only on a wiki will not appear in LRCLIB results.

If a search misses, open **Paste your own** on desktop or Android. Paste plain text, LRC or enhanced LRC, then choose **Save**. This works offline. Saving replaces your custom version. To delete it, choose **Remove custom lyrics** and confirm.

Open **Text style** from the lyrics menu to preview text between 0.5× and 3× the base size, turn on bold or italic, or add space between lines. Desktop changes take effect immediately. On Android, tap **Done** to save. **Restore defaults** brings back automatic sizing on desktop.

Select a timed line to seek. Word highlighting requires word timestamps. Plain text stays readable without synchronization. Use the earlier and later controls to correct an offset in tenths of a second. **Back to now** returns from manual scrolling to the current line.

Turn on **Romanization** in the lyrics menu or **Settings → Lyrics**. Aurestia keeps romanization supplied with the lyrics. On desktop it can fill in missing readings using tone-marked Mandarin pinyin (音乐 → yīnyuè) or Korean Revised Romanization (같이 → gachi). Both work offline without a dictionary download.

Desktop builds with Japanese support can read kana immediately. For kanji, open **Settings → Lyrics → Japanese readings** and install IPADIC for a smaller download or SudachiDict for a larger vocabulary. Activate the dictionary to get Hepburn romaji (東京 → tōkyō), furigana above kanji and search by pronunciation. Both dictionaries work offline once installed. You can switch, disable or remove them at any time.

If a Japanese line containing only kanji gets a Chinese reading, add `[lang:ja]` at the top of your LRC file. Use `[lang:zh]` for Chinese. Without a tag, Aurestia uses the other lines to infer the song language.

The first time you activate a dictionary, **Romanization** starts on and **Reading** (furigana) starts off if you haven't already chosen your layers. Switching dictionaries preserves your choices. Change each layer independently in the lyrics menu. Translation requires a configured service and may send text to that service. Lyrics from a different recording may have different timings.

For a difficult passage, set **From here** and **Up to here** in Practice. Adjust speed with `[` and `]` or pitch with `-` and `=`. Stop repeating to leave the loop. Save a trim range if you always want to skip an introduction or outro. Trimming changes playback, leaving the file intact. Bookmarks save a timestamp and a note so you can return later.

## Data Saver and download progress

On desktop, enable the YouTube Music plugin, then turn on **Settings → Playback → Data Saver**. The player sends each song's title and primary artist to the plugin, including for songs you have locally. It compares the title, recording type, artist and duration before requesting a 64 kbps stream. Available bitrates depend on the plugin. The library entry stays the same.

If a match is missing, unavailable or fails to play, Aurestia uses the original source at its usual quality. That can use more data. Offline-only mode prevents plugin lookups. Turning Data Saver off leaves the current song playing and changes the next preload.

If a finite stream arrives too slowly to keep playing, Aurestia shows download progress and waits for the full song. Playback resumes when the song is ready. Streams must have a known size and fit in the selected buffer. This does not add a permanent download.

## Sound and visuals

Choose an output and adjust the equalizer. Start flat, try a preset or search for your headphones. Compare the adjusted curve with the original, lower the EQ gain if you see a clipping warning, then save the curve. Output-specific settings are useful when switching between speakers and headphones.

Track ReplayGain uses the loudness of each song. Album gain preserves level differences within an album. Both depend on the available tags. Balance, crossfade, fade on pause, speed, pitch and silence skipping are separate controls. A crossfade deliberately overlaps songs. Leave it off when listening to an album with continuous transitions.

The ambient mixer has independent levels for rain, brown noise, vinyl crackle, café, fire, wind, train and waves. **Turn all off** clears the ambient layer.

In the desktop Now Playing panel, click the visualizer’s fullscreen button or press **F** to expand it. **Esc** closes an open chooser or options panel first. Press **Esc** again to return to the previous window mode.

On the visualizer page or in fullscreen, press **S** to browse live previews of all 18 visualizers or use the arrow keys to cycle through them. Press **I** for song information, **L** for lyrics and **O** for options. Each style remembers its own settings. The same styles are available for lobby tiles.

| What you want to see | Styles |
| --- | --- |
| Motion around the cover, with adjustable rotation and space for the artwork | Ring, Burst, Spokes, Halo |
| Levels across the frequency range | Bars, Mirror, LED, Floating dots, Dots |
| Curves and overlapping traces | Wave, Strings, Line, Fill, Ridges |
| Frequency history or a text display | Spectrogram, ASCII bars, ASCII line, Text wave |

## Back up and restore settings

Open **Settings → Downloads and storage**. Save a JSON backup to move saved playback, sound, display, lyric and navigation preferences and server configurations, including library selections. Desktop also includes local music folder paths. Keep the file private. It is unencrypted and can contain server addresses, usernames and folder paths.

Choose **Restore from JSON** and review the number of settings and names of new sources. Only the included settings change. Existing sources, playlists, history, music and downloads stay intact. New sources start disabled. Reopen Aurestia to apply startup preferences, then review the paths and sign in to servers in **Sources** before enabling them. Android requires selecting local music again. The portable format accepts UTF-8 JSON up to 2 MiB.

Passwords, tokens, certificate trust decisions, permissions, managed plugins, cache limits, device-specific download paths and sharing opt-ins stay on the original device. The JSON does not include the library database, artwork, imported files or custom Lobby assets.

On desktop, **Save database copy** writes a separate SQLite snapshot to a new file for archival. It contains private library data. The JSON restore button accepts only portable settings backups.

## Downloads, privacy and integrations

Use Downloads for music you want available without a connection. On desktop, the playback cache keeps up to three streamed songs within the cache limit. It follows the previous song, the current song and the next preload. Open **Settings → Downloads and storage** and enable **Keep streamed songs in memory** to use RAM for new streams. The default is disk. Switching clears temporary copies from the old cache. In RAM mode, songs larger than the configured cache limit can use a rolling buffer and may need to load again. Downloads and local files stay in place. Use explicit downloads for a trip. Check the storage folder, download quality, metered-network permission and policies for keeping favourites and playlist songs before a large transfer.

Wi-Fi and metered streaming quality are independent of download quality. Whether a requested bitrate is available depends on the source. A locally available track can avoid another network transfer.

**Offline only** blocks outside services while keeping your configured music sources available. A configured server can still use the network. Disable remote sources as well if you want to work solely with local files.

- Online lyrics and cover searches can disclose song identifiers or metadata to lookup services. Review the individual privacy toggles.
- Scrobbling reports listening activity to services you configure, including ListenBrainz and Last.fm. You can listen without connecting either.
- Desktop Discord presence is opt-in. It uses the running Discord client and can show title, artist, progress and a public cover link. Without a suitable public image the application artwork can be used. Local artwork is not uploaded to Discord.
- The plugin system can extend sources. Check the origin and permissions of each plugin before installing it. YouTube Music is not a bundled provider.
- The browser relay can serve the app and proxy configured sources. Follow the [deployment guide](../deploy/README.md) before exposing it to other devices.

## Scope of the first release

The desktop build is the reference for this guide. The command-line controller, casting, remote handoff and synchronized rooms are not advertised as working end-to-end in this version. Native media integration, device output choices, offline storage and background playback vary by client. See the [release notes](releases/v0.1.1.md) for upgrade instructions.

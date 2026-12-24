# The app around the lobby

## Shell

- Left rail: Lobby, Library, Playlists, Search, Mixes, Downloads, Sources. Icons only below 1100 px. Bottom bar on phones.
- Top bar: back, page title, search, window controls. 48 px. Custom title bar on Windows and Linux.
- Player bar: cover, title, like, transport, seek with time, volume, output device, queue, lyrics. 72 px. Hidden on the lobby and the player page.
- `Ctrl+K` palette: everything reachable by name. Sections: actions, songs, albums, artists, playlists, settings, presets. First results within one frame of typing.
- Windows smaller than 720 px use the phone layout.

## Library

- Songs: virtual table. Columns can be hidden, resized and sorted. Double click plays from here; the rest of the list becomes the queue.
- Albums and artists: cover grid with adjustable size. Album page groups by disc, shows quality and source, and marks missing tracks.
- Folders: breadcrumb and list, exactly like the disk.
- Version picker (row menu → Versions): source, format, bitrate, size; choose the default, split wrong matches.
- Selection: click, `Shift`, `Ctrl`; drag onto a playlist or the queue.

## Now Playing

| Layout | Content |
|---|---|
| Focus | Cover and controls only |
| Lyrics | Cover left, lyrics right |
| Queue | Cover left, queue right |
| Stage | Fullscreen visualiser with the cover in it |
| Poster | Cover fills the screen, blurred edges, big type |

- Swipe or `1` to `5` changes layout. The choice is remembered. Each layout can hide the elements people do not want.
- Stats for nerds: `FLAC / 24 bit / 96 kHz / 2 914 kbps / Local`, plus output device rate, resampling, and buffer.

## Lyrics

- Active line at 40 % of the height. Neighbours fade; inactive lines blur slightly (off with reduced motion or low power).
- Word sync: the word fills from left to right over its duration. Long words held over 1 s lift slightly.
- Furigana above, romanisation and translation below, each with its own switch.
- Click a line to jump. Scrolling by hand pauses following for 4 s and shows "Back to now".
- Second voice right-aligned, background vocals smaller.
- Practice: select two lines, loop between them, set speed and pitch.

## Visualisers

Bars · Mirror · Ring (around the cover) · Wave (three layers) · Dots · ASCII · Spectrogram. All take colours from the theme or skin, run at display rate, and stop when nothing plays.

## Settings

Sources · Playback · Sound · Lyrics · Appearance · Lobby and widgets · Scrobbling · Downloads and storage · Network and privacy · Shortcuts · About.

- Searchable. Every setting shows its default and can be reset on its own.
- **Network and privacy** lists every outside service, what is sent, and a switch. "Offline only" blocks all of them.

## First start

1. "Where is your music?" On this computer · On my server · Both.
2. Pick folders, or enter address and login. The test runs at once and names the problem: wrong address, wrong password, certificate, blocked by the browser.
3. Pick a skin and a scene. Then the lobby, while the scan continues in the background.

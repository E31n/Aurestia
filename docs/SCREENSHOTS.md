# Aurestia in pictures

[Overview](../README.md) · [Customize your lobby](FEATURES.md#build-a-lobby) · [Artwork credits](../NOTICE.md)

[Lobbies](#snowline) · [Lyrics](#lyrics) · [Queue](#queue) · [Visualizers](#visualizers) · [Smart playlists](#smart-playlists) · [Equalizer](#equalizer) · [Plugins](#plugins) · [Discord](#discord-rich-presence)

Select a screenshot to open it at full resolution. These captures show the Windows desktop app. The first four are still frames from animated lobbies at 2304 × 1440.

These promotional captures show third-party artwork, lyrics, interfaces and marks. [Rights holders can request a correction or removal](#media-corrections-and-removal).

## Snowline

SilverAsh the Reignfrost wears 雪覆伦城. The custom lyric tile follows *あなたは大切な人* by Superrichmimi. It keeps the Japanese line, its romanization and an English translation together below the player.

[![Snowline with SilverAsh, a snowy mountain backdrop and three layers of lyrics](screenshots/snowline.webp)](screenshots/snowline.webp)

<details>
<summary>How to set up the lyric tile</summary>

Enable romanization and translation in the lyrics settings. The song needs timed lyrics with the corresponding text layers. This capture uses a TTML excerpt with a Japanese line, a Latin reading and an English translation.

The [widget definition](examples/lyrics/widget.json) reads the current line from the player. In the landscape layout, the tile replaces Mixes and Radio. Its width is 62 units and its height is 15.6 units. The dark blue background uses `#07102EF7`, with white text at 1.43× scale and 2.6 units of padding.

</details>

## Afterimage

Virtuosa’s *Diversity Oneness* frames the cello in a ring of light. The monochrome tiles leave the cover art and the blue spectrum of SUPERARE’s *Idol* in color.

[![Afterimage with Virtuosa, recent covers and the upcoming songs](screenshots/afterimage.webp)](screenshots/afterimage.webp)

## Witching Hour

Skadi the Corrupting Heart’s Elite 2 animation sits above the recent albums. The crimson ring responds to *Need You* by SUPERARE.

[![Witching Hour with Skadi, deep blue light and crimson playback controls](screenshots/witching.webp)](screenshots/witching.webp)

## Remnant

Kal’tsit’s *Remnant* pairs a dark backdrop with lime controls. The player shows *Butterflies* by Zane Little alongside the next two tracks.

[![Remnant with Kal’tsit, a lime spectrum and the queue](screenshots/remnant.webp)](screenshots/remnant.webp)

## Lyrics

[![Japanese text with a Latin reading and English translation beside Superrichmimi’s cover](screenshots/lyrics.webp)](screenshots/lyrics.webp)

The highlighted line follows playback. Select any timed line to jump there. This example uses a locally prepared TTML excerpt of *あなたは大切な人* with romanization and English translation. The source recording doesn’t have to contain all three layers. See [lyrics setup and practice controls](FEATURES.md#lyrics-bookmarks-and-practice).

## Queue

[![Models by Naishe with the played tracks above it, a request and the rest of the original queue below](screenshots/queue.webp)](screenshots/queue.webp)

Here, *Models* is playing. *Butterflies* was requested with **Play next**. When it finishes, the original queue resumes with *Bubble Gum*. Use **New queue** to start a separate session.

## Visualizers

[![Pink radial spectrum around the cover of Idol in Burst mode](screenshots/burst.webp)](screenshots/burst.webp)

**Burst** wraps the spectrum around the cover. Adjust rotation and the space between the artwork and the bars.

[![The blue and lavender spectrum in Mirror mode](screenshots/mirror.webp)](screenshots/mirror.webp)

**Mirror** reflects the frequency bars along a central line. The same track, *Models* by Naishe, drives the two displays below.

| ASCII | Spectrogram |
| --- | --- |
| [![ASCII spectrum made of plus signs and dashes](screenshots/ascii.webp)](screenshots/ascii.webp) | [![Spectrogram with bands of blue and violet](screenshots/spectrogram.webp)](screenshots/spectrogram.webp) |

[Preview all 18 styles](../README.md#see-the-sound) · [Visualizer settings and shortcuts](FEATURES.md#sound-and-visuals)

The README gallery uses still frames rendered offscreen with Aurestia’s spectrum analyzer, visualizer styles and cover-derived colors. The [tracks below](#recreating-these-setups) supply the audio and artwork.

## Smart playlists

[![The Fresh this month rule matches eight songs in the last 30 days](screenshots/smart-playlist.webp)](screenshots/smart-playlist.webp)

**Fresh this month** uses a rolling 30-day window. Change the rule, sort order or limit to see the new matches before you save.

## Equalizer

[![Loudness preset with gain compensation and per-output controls](screenshots/equalizer.webp)](screenshots/equalizer.webp)

The **Loudness** preset boosts the low and high ends. Hold the comparison control to hear the original signal. Save an adjustment for the current output to keep the headphones and speakers independent.

## Plugins

[![The desktop Plugins page with three installed, disabled plugins and their allowed sites](screenshots/plugins.webp)](screenshots/plugins.webp)

This profile has Monster Siren Records, Spotify and YouTube Music installed. All three are switched off. Each plugin lists the sites it can contact. These are optional extensions, separate from the built-in local, OpenSubsonic and Jellyfin sources.

## Discord Rich Presence

![Listening to Aurestia in Discord with the album cover and elapsed and total time for Bury the Light](screenshots/discord.png)

This separate Discord capture shows *Bury the Light* by Casey Edwards. It demonstrates the **Listening to Aurestia** activity and progress bar. Neither the recording nor the standalone album cover is included in Aurestia.

## Recreating these setups

Choose a preset and point the desktop character library to your local Spine 3.8 packs. The captures use optional packs from [Arkpedia](https://github.com/arkpedia/arkpedia-l2d-assets) with the backgrounds linked by the presets. Character positions can be adjusted independently. The [artwork notice](../NOTICE.md) covers the Arknights material shown here. Game artwork belongs to Hypergryph, Yostar and the respective rights holders.

The character picker bundles [1,399 outfit filenames](../assets/operators.txt) from [Arkpedia](https://github.com/arkpedia/arkpedia-skin-assets/tree/2de60c2701a4f3b6a32850028e6f91222add5505). The matching portraits load from remote links. The filename list contains no images or animation packs.

The eight recordings below were listed as CC0 on Free Music Archive when selected for the preview library. That designation refers to the recordings alone. It does not establish permission to reuse album covers, lyrics or translations. The lyrics were transcribed and timed locally. The separate Discord example is outside this list.

| Song | Artist |
| --- | --- |
| [あなたは大切な人](https://freemusicarchive.org/music/superrichmimi/single/-18/) | Superrichmimi |
| [Idol](https://freemusicarchive.org/music/superare/superficial/idol/) | SUPERARE |
| [Butterflies](https://freemusicarchive.org/music/zane-little/-2/butterflies-1/) | Zane Little |
| [Models](https://freemusicarchive.org/music/naishe/somewhere-on-earth/models/) | Naishe |
| [넌 꼭 잘될 거야](https://freemusicarchive.org/music/superrichmimi/single/-21/) | Superrichmimi |
| [Need You](https://freemusicarchive.org/music/superare/sacred/need-you-1/) | SUPERARE |
| [Bubble Gum](https://freemusicarchive.org/music/sapio/sapio/bubble-gum/) | Sapio |
| [YOU MOVED ON, I CAN'T](https://freemusicarchive.org/music/dj-endre/single/you-moved-on-i-cant/) | DJ Endre |

## Media corrections and removal

Aurestia uses these captures to demonstrate a noncommercial project. Third-party material remains with its respective rights holders. Its appearance implies no endorsement, and the software license grants no permission to reuse it.

Rights holders or their representatives can [open a documentation issue](https://github.com/E31n/Aurestia/issues/new?template=docs_report.yml) titled **Media correction or removal**. Include the page URL or file path, identify the material and your connection to it, and specify the credit correction, replacement or removal you request. Keep private documents and personal details out of the report.

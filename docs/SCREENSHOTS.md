# Four ways to set up your lobby

[Overview](../README.md) · [Customize your lobby](FEATURES.md#build-a-lobby) · [Artwork credits](../NOTICE.md)

These Windows captures show Aurestia during playback at 2304 × 1440. Each is a still frame from an animated lobby. Select a screenshot to open it at full resolution.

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

## Recreating these setups

Choose a preset and point the desktop character library to your local Spine 3.8 packs. The captures use optional packs from [Arkpedia](https://github.com/arkpedia/arkpedia-l2d-assets) with the backgrounds linked by the presets. Character positions can be adjusted independently. The [artwork notice](../NOTICE.md) covers the Arknights material shown here. Game artwork belongs to Hypergryph, Yostar and the respective rights holders.

The preview library uses eight recordings marked CC0 on Free Music Archive. Each link opens the artist’s release with its cover art. The preview uses locally transcribed and timed lyrics. The artist pages may not include synchronized lyrics.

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

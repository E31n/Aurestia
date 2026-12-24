# The lobby

The home screen. A character on a scene, and two groups of panels tilted towards each other. Everything on it can be changed.

Wireframes from the real layout numbers: [landscape](lobby-landscape.svg) · [portrait](lobby-portrait.svg). Data model and maths: [06-home](../contracts/06-home.md).

```text
 (gear)(bell)(search)                       21:40 · 3 240 songs · 214 h
                                         /─────────────────────────────\
                                         | 12  left    Now Playing      |
    (ring)          HERO                 | ▬▬▬▬▬──     Title · Artist   |
   minutes        your art               \─────────────────────────────/
    today                                /──────────\  /───────────────\
                                         | Queues   |  | Library        |
 ┌ "the line being sung right now" ┐     \──────────/  \───────────────/
 [ News: just added ▸ ][ Stats     ]        [ Mixes ][ Radio: Vibe | Shuffle ]
 [ ▪▪▫▫▫            ][ Bookmarks ]       [ Playlists ][ Sources (2) ][ Saved ]
```

## Built-in widgets

| Id | Shows | Tap | Task |
|---|---|---|---|
| `now-playing` | Songs left in the queue as a big number, progress bar, title, artist, next two covers | Player | HOM-12 |
| `queues` | Active queue name, number of queues | Queue switcher | HOM-12 |
| `library` | Song count, watermark icon | Albums | HOM-12 |
| `mixes` | Name of today's top mix | Mixes | HOM-12 |
| `radio` | Two halves: Vibe Radio from the current song, shuffle everything | Starts playing | HOM-12 |
| `playlists` | Most recent playlist, count | Playlists | HOM-12 |
| `sources` | Online or offline per source, badge when one needs attention | Sources | HOM-12 |
| `downloads` | Saved count, progress while downloading | Downloads | HOM-12 |
| `lyric-bubble` | The line being sung, as if the character says it. No lyrics: a greeting that fits the time of day | Lyrics | HOM-13 |
| `news` | Carousel: just added, on this day, pick up where you left off | Opens the item | HOM-13 |
| `ring` | Ring: song progress, minutes today, or day streak (configurable) | Stats | HOM-13 |
| `stats`, `bookmarks` | Small chips with a count | Their page | HOM-13 |
| `clock` | Time, date | | HOM-13 |
| `visualizer` | Bars or wave in skin colours | Fullscreen visualiser | HOM-13 |
| `ambient` | On/off and level per sound | Ambient panel | UIX-25 |
| `hud-actions` | Settings, notices, search, hide panels, next preset | Each its own | HOM-13 |
| `hud-status` | Clock, battery on phones, songs, hours | | HOM-13 |
| `script:<id>` | A user-made widget | Whatever it defines | HOM-15 |

## States

| State | Behaviour |
|---|---|
| Empty library | `now-playing` becomes "Add music" and opens onboarding. Other tiles stay, dimmed |
| Nothing playing | `now-playing` offers the last queue |
| Offline | Local tiles work, `sources` shows the badge, linked art comes from the cache |
| Art still loading | Fallback art first, then a 240 ms crossfade |
| Art failed | Fallback art stays. The customise sheet names the reason |
| Panels hidden (eye icon) | Only scene, hero and a faint eye icon. Any tap brings panels back |

## Customise sheet

Opens from the gear, by holding an empty spot, or with `E`. Changes show live behind it.

- **Scene:** paste a link, pick a file, follow the album cover, or choose a built-in one. Then drag to position, scroll to zoom, sliders for dim and blur, effects.
- **Hero:** the same, plus height, flip, idle motion, or none.
- **Skin:** cards drawn with the real skin. Accent: follow the cover, or fixed.
- **Layout:** starts edit mode.
- **Widgets:** built-in and installed ones, add from file or link, permissions.
- **Presets:** save, rename, duplicate, export, import, reset.

Pasting a link: check → preview → position → done. A wiki page or Zerochan post works as well as a direct image. Problems are named: "That page has no image", "Too big (41 MB)", "Can't reach the site; it will load when you're online".

## Edit mode

- Drag a panel, drag its edges to resize. It stays on its tilted plane while dragging.
- Select a group to change its tilt, side and distance from the edge.
- Snaps to a half-unit grid and to neighbours. Hold `Alt` to turn that off.
- `Ctrl+Z` / `Ctrl+Shift+Z`, `Delete`, arrow keys nudge by 0.5 units.
- Landscape and portrait are edited separately, with a preview of the other.
- Settings can always be reached (`Ctrl+,`, the palette, or holding the screen), so nobody can lock themselves out.
- Leaving with changes asks: keep, save as preset, or discard.

## Built-in skins

| Skin | Material | Type `[verify licences]` | Mood |
|---|---|---|---|
| Signal | White card, hard shadow, one hot bar | Barlow Condensed | Bright, direct |
| Afterglow | Smoked glass, amber edge light | Saira Condensed | Late night |
| Glacier | Frosted pale blue, hairlines | Exo 2 | Cold, clean |
| Vinyl | Matte black, groove rings, paper labels | Oswald | Record shop |
| Lantern | Warm paper, seal-red accents | Cormorant SC | Festival |
| Arcade | Pixel type, two-tone shadows, scanlines | Pixelify Sans | Playful |
| Blueprint | Drafting grid, cyan lines, stencil numbers | Big Shoulders Stencil | Technical |

Each skin restyles panels, icons, badges, gauges and press feedback, not only colours. All artwork is original.

## Default art

- Built-in presets may link official character art from the Arknights wiki or art from Zerochan (owner's choice). They hold the link, a page link for credit, and a built-in fallback.
- Transparent character art suits the hero slot. Full illustrations suit the scene slot.
- Only links that a person checked: the right character, safe for work, correct page.

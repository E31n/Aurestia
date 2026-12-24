# The lobby

The home screen. A character on a scene, and tiles around it that show live data from the app. **Everything on it can be changed, and it is full of life** ([how](language.md#what-makes-the-lobby-alive)): that is the point of Aurestia. The Arknights home screen is the model for both, not for its tilted look (owner, 2026-12-24).

Wireframes from the real layout numbers: [landscape](lobby-landscape.svg) · [portrait](lobby-portrait.svg). Data model: [06-home](../contracts/06-home.md), [07-widgets](../contracts/07-widgets.md).

## How far people can go

| Level | What they do | Where |
|---|---|---|
| 1. Pick | Choose a preset, a scene, a character, a skin | Customise sheet |
| 2. Arrange | Drag, resize, add and remove tiles, for landscape and portrait | Edit mode |
| 3. Tune | Give a single tile its own content, look and actions | Tile settings |
| 4. Build | Make a new widget from blocks and any app data, or start from a copy of a built-in one | Widget builder |
| 5. Code | Write a widget in JavaScript | A folder, reloaded on save |

Every level is undoable, works live, and can be shared as one file.

## Built-in widgets

They are ordinary widgets in `assets/widgets/<id>/`, made from the same blocks everyone has. "Make a copy" opens any of them in the builder.

Lyrics are not on the lobby by default, and no built-in widget shows them (ADR-26). Whoever wants them builds a widget with the `lyric` block; the builder has a template for it.

| Id | Shows | Tap | Settings | Task |
|---|---|---|---|---|
| `now-playing` | Cover, title, artist, progress, songs left; bigger: next songs and controls | Player | cover side, controls, next songs | HOM-12 |
| `queues` | Active queue, the others below | Queue switcher | which queue | HOM-12 |
| `library` | Song count, watermark icon | Albums | songs, albums, artists or hours | HOM-12 |
| `mixes` | Today's top mix with its reason | Mixes | which mix | HOM-12 |
| `radio` | Two halves: Vibe Radio from this song, shuffle everything | Starts playing | both halves | HOM-12 |
| `playlists` | A playlist, or the most recent one; bigger: its songs | Playlist | which playlist, how many songs | HOM-12 |
| `sources` | Online or offline per source, badge when one needs attention | Sources | which sources | HOM-12 |
| `downloads` | Saved songs, progress while downloading | Downloads | | HOM-12 |
| `greeting` | A line that fits the time of day, or one the user wrote, as if the character says it. In no preset | | own line | HOM-13 |
| `news` | Carousel: just added, on this day, pick up where you left off | Opens the item | which parts, speed | HOM-13 |
| `ring` | Ring: song progress, minutes today, or day streak | Stats | what it shows, goal | HOM-13 |
| `stats`, `bookmarks` | Small chips with a number | Their page | which number | HOM-13 |
| `clock` | Time, date | | format, size | HOM-13 |
| `visualizer` | Any visualiser style | Fullscreen visualiser | style, bars | HOM-13 |
| `picture` | A picture from a link or file | | the picture | HOM-13 |
| `shortcut` | An icon and a word | Any app feature | icon, text, action | HOM-13 |
| `hud-actions` | Settings, notices, search, hide tiles, next preset | Each its own | which buttons | HOM-13 |
| `hud-status` | Clock, battery, songs, hours | | which values | HOM-13 |
| `ambient` | On/off and level per sound | Ambient panel | which sounds | UIX-25 |

## Customise sheet

Opens from the gear, by holding an empty spot, or with `E`. Changes show live behind it.

- **Scene:** paste a link, pick a file, follow the album cover, or choose a built-in one. Then drag to position, scroll to zoom, sliders for dim and blur, effects.
- **Hero:** the same, plus height, flip, idle motion, or none.
- **When you touch it**, under the picture of hero and scene: the list of its [reactions](../contracts/06-home.md#living-art). Add one, choose the trigger, draw the spot on the picture, pick a clip by link or file, a gesture, a line of text, a sound, an app action. "Try it" shows it at once.
- **Skin:** cards drawn with the real skin. "Adjust" changes its fonts, corners, borders, shadow and colours, and saves the result as an own skin. Accent: follow the cover, or fixed.
- **Tiles:** starts edit mode.
- **Widgets:** built-in, installed and own ones; add from file or link; permissions; "Build a new one".
- **Presets:** save, rename, duplicate, export, import, reset.

Pasting a link: check → preview → position → done. A wiki page or Zerochan post works as well as a direct image. Problems are named: "That page has no image", "Too big (41 MB)", "Can't reach the site; it will load when you're online".

## Edit mode

- Drag a tile to move it, drag its edges or corners to resize. Select several with `Shift` or a rubber band.
- Snaps to the grid, to neighbours and to equal gaps, with guides. Hold `Alt` to turn that off.
- Tiles next to each other move as one block when the window changes. The editor outlines the block and shows which edge it sticks to; "Keep at" changes that for one tile.
- A shelf with every widget, searchable, each drawn with the user's own data. Drag one onto the canvas.
- Nothing being edited is ever covered: tile settings open on the side with room, the shelf lies below, and the lobby shrinks to what is left. On a phone the bar holds only Undo, More and Done.
- `Ctrl+Z` / `Ctrl+Shift+Z`, `Ctrl+D` duplicates, `Delete`, arrow keys nudge by 1 unit, lock, bring to front.
- Landscape and portrait are edited separately, with a preview of the other and "copy from the other".
- Preview at phone, laptop and ultra-wide size.
- Settings can always be reached (`Ctrl+,`, the palette, or holding the screen), so nobody can lock themselves out.
- Leaving with changes asks: keep, save as preset, or discard.

## Tile settings

Opens beside the selected tile, never over it. Three tabs:

- **Content:** the widget's own settings, with real pickers for playlists, albums, artists, pages, icons, colours and pictures.
- **Look:** variant, fill (colour, gradient, picture, album cover, glass), text and accent colour, border, corners, shadow, opacity, font, text size, padding. Each has "as the skin says".
- **Actions:** what a tap, a double tap, a long press and the scroll wheel do. A searchable list of every app feature, the same one as the command palette, with its options.

"Use this look for all tiles" and "Copy look" save work.

## Widget builder

- Start from a copy of any widget, from one of nine templates (number, text, picture with text, list, buttons, progress, chart, lyrics, empty), or from nothing.
- Three areas: blocks on the left as a tree, the live widget in the middle with the user's own data and skin, the selected block's fields on the right.
- **Data picker:** every value the app offers, by topic, each with its current value next to it. Click to insert. Formats are chosen from examples ("3:41", "3 minutes ago"), nobody has to learn the `{…|…}` notation.
- **Action picker:** the same as in tile settings.
- **Own settings:** any value can become a setting of the widget, so the same widget can be placed twice with different content.
- Different versions for small and large tiles, with a size slider to try them.
- Problems are shown at the block that has them. A "Code" tab shows the `widget.json` for those who want it.
- Saved widgets appear on the shelf at once and can be exported or put into a theme pack.

## States

| State | Behaviour |
|---|---|
| Empty library | `now-playing` becomes "Add music" and opens onboarding. Other tiles stay, dimmed |
| Nothing playing | `now-playing` offers the last queue |
| Offline | Local tiles work, `sources` shows the badge, linked art comes from the cache |
| Art still loading | Fallback art first, then a 240 ms crossfade. Touching it already works |
| Art failed | Fallback art stays. The customise sheet names the reason |
| Widget missing or broken | A quiet tile with its name and "Why?". Never an empty hole, never a crash |
| Tiles hidden (eye icon) | Only scene, hero and a faint eye icon. Any tap brings the tiles back |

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

Each skin restyles tiles, icons, badges, gauges and press feedback, not only colours. All artwork is original.

## Default art

- Aurestia brings **one** picture of its own as a backup: the scene `dawn-relay` with the character `muse-01`, for all presets. No more art is drawn; the owner replaces it (2026-12-24).
- Built-in presets may link official character art from the Arknights wiki or art from Zerochan (owner's choice). They hold the link, a page link for credit, and that backup.
- Transparent character art suits the hero slot. Full illustrations suit the scene slot.
- Only links that a person checked: the right character, safe for work, correct page.

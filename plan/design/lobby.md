# The lobby

The home screen. A character on a scene, and tiles around it that show live data from the app. **Everything on it can be changed, and it is full of life** ([how](language.md#what-makes-the-lobby-alive)): that is the point of Aurestia. The Arknights home screen is the model for both, not for its tilted look (owner, 2026-12-24).

Wireframes from the real layout numbers: [landscape](lobby-landscape.svg) · [portrait](lobby-portrait.svg). Data model: [06-home](../contracts/06-home.md), [07-widgets](../contracts/07-widgets.md).

## How far people can go

| Level | What they do | Where |
|---|---|---|
| 1. Pick | Choose a lobby, a scene, a character, a skin | All lobbies |
| 2. Arrange | Drag, resize, add and remove tiles, for landscape and portrait | The loose lobby |
| 3. Tune | Give a single tile its own content, look and actions | On the tile itself |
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
| `library` | A turntable and the song count; wide: a shelf of the songs | Albums | songs, albums, artists or hours | HOM-12 |
| `mixes` | Today's top mix with its reason | Mixes | which mix | HOM-12 |
| `radio` | Two halves: Vibe Radio from this song, shuffle everything | Starts playing | both halves | HOM-12 |
| `playlists` | A playlist, or the most recent one; bigger: its songs | Playlist | which playlist, how many songs | HOM-12 |
| `sources` | Online or offline per source, badge when one needs attention | Sources | which sources | HOM-12 |
| `downloads` | Saved songs, progress while downloading | Downloads | | HOM-12 |
| `greeting` | A line that fits the time of day, or one the user wrote, as if the character says it. In no preset | | own line | HOM-13 |
| `news` | Carousel: just added, on this day, pick up where you left off | Opens the item | which parts, speed | HOM-13 |
| `ring` | Ring: song progress, minutes today, or day streak | Stats | what it shows, goal | HOM-13 |
| `stats`, `bookmarks` | Small chips with a number | Their page | which number | HOM-13 |
| `top`, `recent`, `artists`, `favourites` | Most played songs with their count; covers of the last songs; faces of the artists; the liked songs | Plays or opens the item | | HOM-16 |
| `sleep` | The sleep timer: 15, 30 or 60 minutes, then what is left | Sets it | | HOM-16 |
| `clock` | Time, date | | format, size | HOM-13 |
| `visualizer` | Any visualiser style | Fullscreen visualiser | style, bars | HOM-13 |
| `picture` | A picture from a link or file | | the picture | HOM-13 |
| `shortcut` | An icon and a word | Any app feature | icon, text, action | HOM-13 |
| `hud-actions` | Settings, notices, search, hide tiles, next preset | Each its own | which buttons | HOM-13 |
| `hud-status` | Clock, battery, songs, hours | | which values | HOM-13 |
| `ambient` | On/off and level per sound | Ambient panel | which sounds | UIX-25 |

## Changing it by hand

There is no side panel, no sheet and no properties form for the lobby. You touch the thing itself, where it is, and it answers (owner, 2026-12-25; [ADR-66](../decisions.md)).

**Loose and fixed.** The lobby is fixed while you use it. The grip button in the corner, `E`, or a double click on the empty sky makes it loose: every tile drops off its place by a few pixels and shows its corners, the hand of cards rises at the lower edge. `Esc`, `E` or a click on the sky fixes it again. The music and everything on the tiles go on.

| You do | It does |
|---|---|
| Drag a tile | It moves. Neighbours make room, guides show what it lines up with. `Alt` turns snapping off |
| Pull an edge or a corner | It gets larger or smaller, and shows more or less while you pull |
| Press the folded corner, or `F` | It turns over to its next content: songs, albums, hours. Only if it has more than one |
| Press a word, number, cover or button on a loose tile | That part offers its alternatives right there, as a small ring of chips around it, each showing the real value. A word you may write yourself becomes a text field in place |
| Throw a tile off the lower edge, or `Delete` | It goes back into the hand |
| Pull a card up from the hand | It is a new tile, drawn with your own data. Type while the hand is up to find one |
| Drag the character or the scene, scroll on them | They move and grow. Up and down on the empty sky makes the scene brighter or darker |
| Drop a picture, a link or a song anywhere, or paste it | A picture with a transparent ground becomes the character, any other the scene, a song or playlist a tile. One chip offers the other choice |
| Hold a spot on the character | A speech bubble opens there: write what it says, or choose what a touch does. The spot is drawn as large as you pull it |
| Press the swatch on a selected tile | Four colours of the cover, the theme's, and a pipette for any colour of the scene. Beside it the tile's ground: glass, solid, cover, none |

- Several tiles: `Shift`+click or a rubber band over the sky. They move, line up and go as one.
- Every change can be undone: `Ctrl+Z`, and a chip that stays for four seconds after a change.
- What is touched is never covered: chips open on the side with room and are gone with the next touch.
- Everything also works with the keyboard: `Tab` goes from tile to tile, arrows move by 1 unit, `Shift`+arrows resize, `Enter` goes into a tile and from part to part, `F`, `Delete`, `Ctrl+D`, `Ctrl+Z`, `Esc`.
- Landscape and portrait are kept apart; the first time one is empty it is filled from the other.
- A tile that is too small for a finger on a phone gets a small mark with the reason. It is still allowed.
- Nobody can lock themselves out: `Ctrl+,`, the palette and holding the screen always lead to the settings.
- The first change to a built-in lobby makes a copy, and one line says so.

**All lobbies.** Zooming out (`Ctrl`+scroll, the layers button, or a pinch) shows every lobby side by side, each alive and small. Press one to be in it. There: a new one, duplicate, rename in place, delete, share as a file, and a file dropped here is shown with what it brings before anything is applied. Skins are the same view one level down: your own lobby, drawn in each skin.

Pasting a link: check, then the picture is there, then drag it into place. A wiki page or Zerochan post works as well as a direct image. Problems are named where the picture would be: "That page has no image", "Too big (41 MB)", "Can't reach the site; it will load when you're online".

**Actions.** What a tap, a double tap, a long press and the wheel do is changed on the tile: hold a loose tile, and the four gestures appear around it with what each does now. Pressing one opens the command palette to choose from every feature of the app.

The settings page "Lobby" has no layout controls. It holds what is not a thing on the lobby: motion, sounds, permissions of widgets, and "Open all lobbies".

## Widget builder

- Start from a copy of any widget, from one of nine templates (number, text, picture with text, list, buttons, progress, chart, lyrics, empty), or from nothing.
- Three areas: blocks on the left as a tree, the live widget in the middle with the user's own data and skin, the selected block's fields on the right.
- **Data picker:** every value the app offers, by topic, each with its current value next to it. Click to insert. Formats are chosen from examples ("3:41", "3 minutes ago"), nobody has to learn the `{…|…}` notation.
- **Action picker:** the command palette, as on a tile.
- **Own settings:** any value can become a setting of the widget, so the same widget can be placed twice with different content.
- Different versions for small and large tiles, with a size slider to try them.
- Problems are shown at the block that has them. A "Code" tab shows the `widget.json` for those who want it.
- Saved widgets are in the hand at once and can be exported or put into a theme pack.

## States

| State | Behaviour |
|---|---|
| Empty library | `now-playing` becomes "Add music" and opens onboarding. Other tiles stay, dimmed |
| Nothing playing | `now-playing` offers the last queue |
| Offline | Local tiles work, `sources` shows the badge, linked art comes from the cache |
| Art still loading | Fallback art first, then a 240 ms crossfade. Touching it already works |
| Art failed | Fallback art stays. The picture itself names the reason while the lobby is loose |
| Widget missing or broken | A quiet tile with its name and "Why?". Never an empty hole, never a crash |
| Tiles hidden (eye icon) | Only scene, hero and a faint eye icon. Any tap brings the tiles back |

## Built-in skins

| Skin | Material | Type `[verify licences]` | Mood |
|---|---|---|---|
| Signal | Thin glass, one border, the accent of the theme. The default | Inter | Calm |
| Snowline | Ice and cobalt enamel, contour lines, red stitching | Instrument Serif | Cold, noble |
| Velvet | Curtain folds, gold corners, one silver tile | IM Fell English SC | Theatre at night |
| Harvest | Rice paper, indigo waves, jade, an ear of wheat | Federo | Warm, wide |
| Samizdat | Torn paper, letters cut out of newspapers, red thread, halftone posters | Russo One, Oswald, Courier Prime | Forbidden records in the snow |
| Radiograph | Teal X-ray glass lit at the edge, organs that hear and beat | Cinzel, Sacramento for the song | Records on old X-ray film |
| Afterimage | White card with halftone and pencil, slate, one pure blue | Jost | A dark stage, very quiet |
| Witching Hour | Night-blue linen, moons, one crimson banner, paper figures | Gloock | Midnight |
| Orrery | Charcoal with orbit rings, three-coloured stripes, misprinted titles, cream cards | Outfit | Music of the spheres, a space programme of the seventies |
| Sanguine | Black and crimson glass with cut corners, thorns, a gold star, ivory cards. The tiles stand on the left | Playfair Display Black | Warfarin: blood, glass and candlelight |
| Goldtassel | Cream cards, yellow suns that turn, cobalt banners | Inter | Namtch: a golden canyon at noon |
| Afterglow | Smoked glass, amber edge light | Saira Condensed | Late night |
| Glacier | Frosted pale blue, hairlines | Exo 2 | Cold, clean |
| Vinyl | Matte black, groove rings, paper labels | Oswald | Record shop |
| Lantern | Warm paper, seal-red accents | Cormorant SC | Festival |
| Arcade | Pixel type, two-tone shadows, scanlines | Pixelify Sans | Playful |
| Blueprint | Drafting grid, cyan lines, stencil numbers | Big Shoulders Stencil | Technical |

Each skin restyles tiles, icons, badges, gauges and press feedback, not only colours. All artwork is original.

## Default art

- Every theme can replace the bundled static waterfall scene. If the selected background is absent or unreadable, use the bundled image. A theme-coloured gradient covers the brief wait for decoding. Never substitute the scene for a missing character.
- Built-in presets may link official character art from the Arknights wiki or art from Zerochan (owner's choice). They hold the link and that backup. The eleven that come with the app show Amiya, Rosmontis, Phantom, SilverAsh, Lappland, Shu, Zima, Aphrissa, Virtuosa, Skadi and Dorothy, from arkpedia.net or its files on jsDelivr, always at a fixed revision. Sanguine and Goldtassel show Warfarin and Namtch from the official Endfield site, whose file names contain a hash of the picture.
- Transparent character art suits the hero slot. Full illustrations suit the scene slot.
- Only links that a person checked: the right character, safe for work, correct page.

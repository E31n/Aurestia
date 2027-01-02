# 06 · Lobby: document, layout, art, skins

The home screen is a JSON document: a **scene** (background), a **hero** (character), a **skin** (look) and **tiles** on a canvas. Each part can be replaced without touching the others. The core validates and edits the document, works out where every tile goes, and loads the art. Screens only draw.

Tiles are flat, ordinary interface elements (ADR-21), so anything the app can show can sit in one. What a tile shows is a widget: [07-widgets](07-widgets.md).

Reference document: [`golden/signal-lobby.json`](golden/signal-lobby.json). Wireframes drawn from it: [landscape](../design/lobby-landscape.svg), [portrait](../design/lobby-portrait.svg).

## Document

```rust
pub struct HomeDoc { pub schema: u32 /* missing means 1, whatever the app writes by now */, pub id: String, pub name: String, pub scene: Scene, pub hero: Option<Hero>, pub skin: SkinRef, pub motion: Motion, pub layouts: Layouts }
pub struct Point { pub x: f32, pub y: f32 }     pub struct Size { pub w: f32, pub h: f32 }     pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }     // in JSON: [x, y], [w, h], [x, y, w, h]
pub struct Scene { pub art: ArtRef, pub fit: Fit, pub focal: Point, pub scale: f32, pub dim: f32, pub blur: f32, pub parallax: f32, pub effects: Vec<Effect>, pub reactions: Vec<Reaction> }
pub struct Hero { pub art: ArtRef, pub anchor: Point, pub height: f32, pub flip: bool, pub parallax: f32, pub idle: Idle, pub reactions: Vec<Reaction> }
pub enum Fit { Cover, Contain }      pub enum Idle { Still, Breathe, Sway }
pub struct Effect { pub effect: EffectKind, pub amount: f32 }    pub enum EffectKind { Embers, Snow, Rain, Petals, Dust, Sparks, Shards, Scanlines, Grain, Strings }
pub struct Reaction { pub when: Trigger, pub spot: Option<Rect> /* part of the picture, 0 to 1. None: all of it */, pub clip: Option<ArtRef>, pub gesture: Option<Gesture>, pub say: Option<String>, pub sound: Option<SoundRef>, pub action: Option<Action> /* Tap, Double and Hold only */ }
pub enum SoundRef { Skin { name: String }, Link { url: String }, File { path: String } }
pub enum Trigger { Tap, Double, Hold, Hover, Open /* the lobby appears */, Song /* a new one starts */, Like, Playing, Paused }     pub enum Gesture { Hop, Nod, Shake, Notes /* fly off where it was touched */ }
pub struct SkinRef { pub id: String, pub accent: Accent }
pub enum Accent { Auto, Neutral, Fixed { color: Rgba } }         // Auto follows the playing cover, Neutral is grey. In documents "auto", "neutral" or a colour
pub struct Motion { pub pointer: f32, pub gyro: f32, pub beat: f32, pub idle: f32 /* particles, emblems, light */ }                // 0 = off, 1 = normal
pub struct Layouts { pub landscape: Layout, pub portrait: Layout }
pub struct Layout { pub tiles: Vec<Tile>, pub hero_index: u16 /* default 0 */ }                       // later tiles lie on top
pub struct Tile { pub id: String, pub widget: String, pub rect: Rect, pub pin: Option<Pin>, pub style: TileStyle, pub config: serde_json::Value, pub actions: TileActions, pub hidden: bool, pub locked: bool }
pub struct Pin { pub x: PinX, pub y: PinY }     pub enum PinX { Left, Center, Right, Stretch }     pub enum PinY { Top, Middle, Bottom, Stretch }
pub struct TileActions { pub tap: Option<Action>, pub double: Option<Action>, pub hold: Option<Action>, pub scroll_up: Option<Action>, pub scroll_down: Option<Action> }
pub struct Action { pub name: String, pub args: serde_json::Value, pub grants: Option<Vec<Permission>> }     // any app feature: 07-widgets, "Actions". `grants`: see "Theme pack"
pub struct TileStyle { pub variant: Variant, pub fill: Option<Paint>, pub picture: Option<ArtRef>, pub ink: Option<String>, pub accent: Option<String>, pub border: Option<Stroke>, pub corner: Option<Corner>, pub corner_size: Option<f32>,
                       pub shadow: Option<f32>, pub frosted: Option<bool>, pub opacity: Option<f32>, pub pad: Option<f32>, pub font: Option<FontRef>, pub text_scale: Option<f32>, pub lean: Option<[Point; 4]>, pub mirror: Option<bool> }
pub enum Variant { Hero, Tile, Accent, Quiet, Bubble, Banner, Chip, Gauge, Bare }
```

- The skin decides how each `variant` looks. Every other field of `TileStyle` overrides the skin for this one tile; missing means "as the skin says".
- `config` holds the widget's own settings for this tile. The same widget can be placed many times with different settings.
- `hold` is a long press, or the right mouse button.
- Short JSON form: `"accent": "auto"` or `"#E9B44C"`.
- Defaults: `fit` cover, `focal` [0.5, 0.5], `scale` 1, `dim` and `blur` 0, `parallax` 0.02 for the scene and 0.05 for the hero, `anchor` [0.5, 1], `height` 1, `idle` still, `amount` 1, `accent` auto, all four of `motion` 1, `variant` tile, `config` an empty object. Everything else: empty, none or false.

| Field | Range | Out of range |
|---|---|---|
| `rect` = x, y, width, height | inside the canvas; at least 6 × 5 units | clamp |
| tiles per layout | at most 60 | reject the edit |
| `opacity` / `text_scale` / `corner_size` / `pad` | 0.1 to 1 / 0.5 to 3 / 0 to 20 / 0 to 10 | clamp |
| `lean` | every corner moved by at most 8 units | clamp |
| unknown `widget` | | keep it, show a "missing widget" tile |
| unknown variant, effect, fit, corner … | | leave it out with [`read_tolerant`](01-core.md#reading-documents), say so in edit mode |
| unknown action | | keep it, do nothing, say so in edit mode |
| `schema` newer than the app | | read what can be read |

A document that is built in, newer than the app or had parts left out is never written over: the first change makes a copy, says so, and works on that ([why](01-core.md#reading-documents)).

## Where tiles go

[`plan/tools/lobby.py`](../tools/lobby.py) is the reference. HOM-01 must give the numbers in [`golden/layout.json`](golden/layout.json) within 0.01 px. Android asks the core and has no solver of its own.

- The canvas is 160 × 90 units in landscape and 90 × 160 in portrait. Portrait is used when the window is taller than wide.
- One unit is `min(width / canvas width, height / canvas height)`, so every tile always fits.
- On a touch screen every press area is at least 44 × 44 px where there is room: it grows into free space, never over a neighbour, and between two the nearer one gets the touch. The editor marks tiles that would be smaller than that on a phone of 360 × 640.
- Tiles at most 3 units apart form a **block** and move together.
- Each block follows the nearer edge on each axis. It stays centred if the two distances differ by at most 10 % of the canvas width or 15 % of its height.
- On the short axis, split spare room evenly between the two edges up to 15 % of the scaled canvas length. Only the rest follows the block's edge. This keeps rows together in landscape and columns together in portrait. On the long axis, all spare room follows the block's edge.
- An explicit `pin` takes a tile out of its block. Its pin applies to all spare room on both axes. `Stretch` adds that room to the tile's size.
- Zoom scales every tile and the canvas unit by one factor. Left blocks scale from the left window edge, right blocks from the right edge and central blocks from the middle. All use the vertical middle of the stage.
- Zooming out always applies in full. Zooming in stops at the largest factor up to the requested zoom that preserves each tile's distance to the nearest window edge and the gaps between tiles.
- Inside a tile, a unit is at least 6 px in landscape and 8 px in portrait. Above 100 % zoom, divide that minimum by the window zoom. The widget gets its width and height in these units, rounded to a tenth. This keeps its [view](07-widgets.md#manifest) stable through small resizes.
- Scene and hero are placed relative to the window, not the canvas.
- `heroIndex` counts the tile entries drawn before the hero. It defaults to zero and is capped at the length of the list when drawing. Hidden tiles keep their position in the count. Hits follow the same order from front to back.

## Drawing it

| Part | How |
|---|---|
| Tile body | An ordinary element with fill, border, radius and shadow from skin and `style` |
| Tile content | The block renderer (HOM-15 in GPUI, AND-09 in Compose) |
| Frosted tiles | GPUI has no backdrop blur (checked in source, 2026-12-24). Blur the scene once on the CPU when it changes; each frosted tile shows its own part of the blurred copy |
| Depth | Pointer or gyro shifts scene and hero by a few units. Tiles stay where they are |
| Strings | Five strings, one per frequency band from bass to air, run behind the hero from the left edge to the emblem of `now-playing`. They swing with the music and can be plucked with the pointer |
| Emblems, ornament | Layers of one colour each, moved by turning, shifting and scaling only ([skins](#skins)) |

## Art links

```rust
pub enum ArtRef { Link { url: String, fallback: String }, File { path: String }, Cover, Builtin { id: String } }
pub enum ArtState { Ready { path: String, width: u32, height: u32, moving: bool, page: Option<String> }, Loading { fallback: String }, Fallback { id: String, reason: ArtProblem } }
pub enum ArtProblem { Offline, NotAnImage, TooLarge, Blocked, NotFound }
pub struct ArtPreview { pub link: String, pub image_url: String, pub page: Option<String>, pub path: String, pub width: u32, pub height: u32, pub bytes: u64, pub has_alpha: bool }   // answer to Query::ArtPreview
```

Replacing a character changes only `Hero.art` in one `SetHero` edit. Its feet stay at `anchor` even when the aspect ratio changes. The editor lists built-in characters, saved lobbies and searchable operator and outfit names in `assets/operators.txt` from the same pinned Arkpedia revision as the presets. The picker requests a remote preview only when a nonempty filter leaves one choice. Selecting a remote entry in a list first narrows the filter. An explicit file or link choice always targets the character, even for opaque pictures.

People paste any of these in settings, and it works:

| Pasted link | How it resolves |
|---|---|
| Direct image | Used as is |
| Wiki file page (`…/wiki/File:Name.png`) | `/api.php?action=query&titles=File:Name.png&prop=imageinfo&iiprop=url\|size\|mime&format=json` → `imageinfo[0].url` |
| Zerochan post (`zerochan.net/3125975`) | `https://www.zerochan.net/3125975?json` → `full` |
| Any other page | `og:image`, after confirming it is an image |

Load order: cache → network → previously cached copy → built-in fallback. The lobby never shows an empty hole or a spinner.

A `path` is a file on desktop and Android. In the browser it is a key; `Query::Blob` returns the bytes. `au_ui_kit::picture(path)` hides the difference.

- Limits: `http`/`https` only, 5 redirects, 45 s, 32 MiB, 8192 × 8192. Decide the type from magic bytes, never from the header. Accept PNG, APNG, JPEG, WebP, GIF. Reject SVG and HTML.
- Store a copy scaled to at most twice the display size. Moving pictures stay as they came: at most 2 048 px, 600 frames and 32 MiB.
- Short sounds (`SoundRef`) are fetched, kept and evicted the same way: WAV, Ogg, Opus or MP3 by their magic bytes, at most 10 s and 2 MiB.
- Cache for good. Revalidate with the ETag after 30 days, in the background. Evict least recently used above 256 MiB; art used by a saved preset is never evicted.
- User agent: `Aurestia/<version>`. Zerochan's API rules ask for the project name **and the user's Zerochan username** and may ban anonymous clients, so append ` - <art.zerochan_user>` when set. At most 1 request per second per host.
- Never fake a browser user agent: the wiki's API answered an honest one and rejected a bare `Mozilla/5.0`.
- Keep the page URL and show "Art source" at the picture on the loose lobby, so artists get credit.
- The repository and the installers contain **links, never the artwork itself**. Every bundled image is original or openly licensed.

Browser limits (checked 2026-12-24): `static.zerochan.net` images allow cross-origin reads, so they work directly. `arknights.wiki.gg` sends no CORS header, and Zerochan's JSON is unconfirmed, so on the web both go through the relay's art proxy (CON-01). Without a relay, web shows the fallback and says why.

## Living art

Hero and scene can move and answer, like the living skins people know from games (owner, 2026-12-24). The picture itself loops: GIF, animated WebP or APNG from a link or a file, later also video (UIX-26). `reactions` say what happens when:

- **Trigger.** `Tap`, `Double`, `Hold` and `Hover` may belong to a `spot`; where spots overlap, the smallest one answers. `Open`, `Song` and `Like` happen by themselves. `Playing` and `Paused` last: their clip loops as long as that is true, for example a sleeping picture while nothing plays. Only what the user does on purpose, `Tap`, `Double` and `Hold`, can run an `action`: "next song" on `Song` would never end.
- **What happens.** Everything that is set, at the same time: a `clip` plays once and the loop goes on, a `gesture` moves the picture, `say` shows a line of text, `sound` plays a short sound over the music, `action` runs any app feature. The screen sends the last two as `HomeIntent::Sound` and `Act`, so nothing depends on places in a list.
- A new touch replaces the clip that is playing. An action never waits for a clip that is still loading. Clips are decoded when they are needed and kept at the size they are drawn. All moving pictures of the lobby together keep at most 64 MiB of decoded frames.
- With reduced motion the first frame stands still. Text, sound and action work all the same.
- `au_home::react` decides which reaction fires, for the desktop and for Android.
- Live2D and Spine files cannot be supported: their runtimes are closed or do not fit GPL-3.0.

## Skins

A skin is a folder: `skin.json` plus fonts and textures. No code.

```rust
pub struct Skin { pub id: String, pub name: String, pub author: String, pub license: String, pub base: SkinBase, pub looks: BTreeMap<Variant, TileLook>, pub fonts: SkinFonts, pub icon: IconStyle, pub bar: AccentBar,
                  pub badge: BadgeStyle, pub gauge: GaugeStyle, pub motion: SkinMotion, pub emblems: BTreeMap<String /* widget id */, Emblem>, pub ornaments: BTreeMap<Variant, Vec<Ornament>>, pub cutout: Option<Cutout>, pub sfx: BTreeMap<String, String> }
pub struct Emblem { pub layers: Vec<Layer> }     // on a square of 100 × 100, the first one at the back, at most 16
pub struct Layer { pub path: String /* SVG path data */, pub color: String, pub line: Option<f32> /* width of a line. None: filled */, pub dash: Vec<f32>, pub opacity: f32, pub motion: LayerMotion, pub beats: f32 /* length of one round */, pub by: f32 /* how far: degrees, or parts of 100. Below 0 the other way round */, pub pivot: Point }
pub enum LayerMotion { Still, Spin, Swing, SlideX, SlideY, Blink, Kick /* grows with the bass */ }
pub struct Ornament { pub layers: Vec<Layer>, pub at: Pin /* Stretch: repeated along the whole edge */, pub offset: Point, pub size: Size, pub outside: bool /* may leave the tile */ }     // at most 8 per variant, with 24 layers together
pub enum SkinBase { Light, Dark }
pub struct TileLook { pub fill: Paint, pub ink: String, pub ink_muted: String, pub border: Option<Stroke>, pub corner: Corner, pub corner_size: f32, pub texture: Option<Texture>, pub frosted: bool, pub shadow: f32,
                      pub lean: Option<[Point; 4]> /* top left, top right, bottom right, bottom left */, pub glow: Option<Stroke>, pub cutout: bool, pub mirror: bool }
pub struct Cutout { pub pieces: Vec<Piece> /* 1 to 12 */, pub scale: f32, pub thread: Option<Stroke> /* its width in parts of the letters */, pub pins: bool }
pub struct Piece { pub font: FontRef, pub ink: String, pub fill: Option<String>, pub edge: Option<String>, pub shade: Option<String>, pub turn: f32 /* degrees, at most 30 */, pub rise: f32 /* parts of the letter, at most 0.5 */, pub scale: f32 }
pub enum Paint { Solid(String), Linear { angle: f32, stops: Vec<Stop> } }    pub struct Stop { pub at: f32, pub color: String }    pub enum Corner { Square, Round, Cut, Torn }
pub struct Stroke { pub color: String, pub width: f32 }                             pub struct Texture { pub file: String, pub opacity: f32, pub tile: bool }
pub struct SkinFonts { pub display: FontRef, pub body: FontRef, pub numeral: FontRef, pub caps: bool /* labels in capitals */, pub tracking: f32, pub label: Option<FontRef> /* None = as body */, pub label_scale: f32 /* 0.5 to 2 */ }
pub struct FontRef { pub file: Option<String> /* None = UI face */, pub family: String, pub weight: u16 }
pub struct IconStyle { pub folder: Option<String> /* SVGs with the names of the app's icons; None = those */, pub stroke: f32 /* only for icons of the skin that are lines */, pub watermark: f32 /* opacity; above 0 a widget without a place for its sign gets it beside its content */ }
pub struct AccentBar { pub edge: Edge, pub thickness: f32, pub overhang: f32 }      pub enum Edge { None, Top, Right, Bottom, Left }
pub struct BadgeStyle { pub fill: Paint, pub ink: String, pub corner: Corner }      pub struct GaugeStyle { pub fill: String, pub track: String, pub width: f32, pub round: bool }
pub struct SkinMotion { pub entrance: Entrance, pub press: Press, pub beat: f32 }   pub enum Entrance { Slide, Fade, None }   pub enum Press { Sink, Flash, Invert }
```

- `looks` needs `tile`; every other variant falls back to it.
- Lengths are lobby units. `sfx` maps `press`, `open`, `back` and `swap` to a file, played like the `sound` of a reaction; without a file there is silence.
- **Leaning cards.** `lean` moves each corner of a card by some units, for the wall of a room seen at an angle. Border, material, light and shadow follow the shape; ornaments follow the edge they stand at. Words stay upright, the press area stays `rect`, and a lobby keeps the shapes apart, not only the rectangles. A leaning card is not frosted. The content gives way at a side that leans in; above and below only as far as both corners do.
- `Corner::Torn` gives a ragged edge as rough as `cornerSize`, the same one every time. `glow` is light along the inside of the edge; its width is how far it reaches.
- **Cut-out titles.** On looks with `cutout`, a title of one line gets a scrap for every letter: `pieces[0]` for the first letter, the others in turn, so a title never jumps. A script with joined letters or one that runs from right to left, and a title that would shrink below 72 %, is set as usual. For screen readers it stays one word. The ink of a piece needs 4.5:1 on its `fill`, or on every such look if it has none.
- **The line under a title** can have a face of its own: `fonts.label` is for all text of the role `label`, in the look's `inkMuted`. GPUI cannot space letters, so a wide face brings its spaces along; `tracking` says how much, for measuring.
- `mirror` lets rows run from right to left and swaps the sides of words, so signs stand right of their titles. The widget itself stays the same.
- **Emblems.** Every widget has one, made of single-colour layers, each with one simple motion. The skin's emblem for that widget wins, else the widget's own ([manifest](07-widgets.md#manifest)) in the skin's colours. A round is counted in beats of the playing song, or in half seconds when the beat is unknown.
- **Ornaments** decorate a variant: ticks, corner marks, a strip over an edge. They lie under the text, catch no press, and do nothing for screen readers.
- Limits of a layer: `path` 4 KB, `beats` 0.25 to 64, `dash` up to 8 lengths above 0.
- Colours are `#RRGGBBAA` or token names (`accent`, `surface`, `ink`). `accent` follows the album cover when `Accent::Auto`. Short JSON form of a `Paint`: `"#FFFFFFEE"` or `{ "angle": 90, "stops": [{ "at": 0, "color": "#FFFFFF" }, { "at": 1, "color": "#DDDDDD" }] }`.
- The loader rejects a skin whose `ink` on `fill` is below 4.5:1 contrast at the default accent, and adjusts `accent` text at runtime to keep 4.5:1. A user's own tile style only gets a warning: it is their screen.
- Built-in ids: `aurestia.<name>`, the names are in [lobby](../design/lobby.md#built-in-skins). Changing a skin in the app saves a copy named `user.<name>`.

## Editing

```rust
pub enum LayoutKind { Landscape, Portrait }
pub enum EditOp { MoveTiles { layout: LayoutKind, tiles: Vec<TileMove> }, AddTile { layout: LayoutKind, tile: Tile }, RemoveTiles { layout: LayoutKind, tiles: Vec<String> }, SetTile { layout: LayoutKind, tile: Tile },
    Reorder { layout: LayoutKind, tile: String, to: u32 }, SetScene { scene: Scene }, SetHero { hero: Option<Hero> }, SetSkin { skin: SkinRef }, SetMotion { motion: Motion }, ResetLayout { layout: LayoutKind } }
pub struct TileMove { pub id: String, pub rect: Rect }
pub enum EditError { NoSuchTile, DuplicateId, TooManyTiles, Invalid(String) }
pub struct PresetSummary { pub id: PresetId, pub name: String, pub builtin: bool, pub active: bool, pub skin: String }
pub struct PackReview { pub id: String, pub name: String, pub author: String, pub license: String, pub art_hosts: Vec<String> /* of pictures, clips and sounds */, pub widgets: Vec<WidgetReview>, pub actions: Vec<Action> /* what its tiles and pictures do when touched */, pub wants: Vec<Permission> /* for those */, pub has_skin: bool, pub warnings: Vec<String> }
```

- `apply(&HomeDoc, &EditOp) -> Result<HomeDoc, EditError>` is pure. Undo keeps 100 documents. A drag is one undo step.
- Snapping: 1 unit grid, plus the edges and centres of tiles within 1.5 units, plus equal gaps.

## Shared lobby (`.aurx`)

- A locked archive: `AURX`, one byte for the version (1), a nonce of 24 bytes, then the zip, encrypted with XChaCha20-Poly1305. Every copy of the app has the same key, and the source is open, so the lock is no secret and no proof of an author. It refuses ordinary zips and files that were edited or damaged. **What keeps people safe are the checks below.** The user never sees a password.
- The zip: `pack.json` (`schema`, `name`, `author`, `license`, `home`), optional `skin/`, `widgets/<id>/`, `media/`, `preview.webp`. It contains every own or installed widget the lobby uses, and every picture, video, sound and skeleton (with its atlas, pages and layers) from this computer. What is behind a link stays a link, and no picture from the cache of links travels.
- Every file must be of a kind that a lobby uses, by its name and by its first bytes: pictures, sounds, fonts, JSON, skeletons, atlases, texts, and scripts inside `widgets/` only. Anything else refuses the whole file.
- Installed files go to `lobbies/<review id>-<number>/` in the data folder, and the paths in the lobby point there. Deleting the last lobby that uses them deletes them as well. Afterwards the user chooses whether the `.aurx` file stays.
- Import never writes outside its own folder: reject absolute paths, `..`, symlinks, more than 500 files, more than 256 MiB unpacked.
- Import shows a review first (`PackReview`): what it contains, which hosts its art links use, which permissions its widgets want, and what its tiles and pictures do when touched. Nothing is fetched or run before the user confirms.
- **Actions from a pack are not the user's own.** What is confirmed holds for the pack's widgets, each as far as it asks for it, and for its actions. Import writes it into `grants` of every action in the document: tiles, reactions and settings of kind `action`, whatever stood there before. Such an action may do only that, and nothing at all when nothing was confirmed. Links to hosts that were not allowed do not come along: a picture shows its fallback, a sound is gone. An action set in the app has no `grants` and may do everything. Export leaves `grants` out.
- Export refuses to embed cached copies of linked art. It keeps the link.

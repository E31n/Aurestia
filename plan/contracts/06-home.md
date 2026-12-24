# 06 · Lobby: document, solver, art, skins

The home screen is a JSON document. The core validates and edits it, solves the layout and loads the art. Renderers only project and paint, so GPUI (desktop, web) and Compose (Android) stay identical.

Five parts, each replaceable without touching the others: **scene** (background), **hero** (character), **skin** (panel look), **stage** (camera), **layouts** (where panels sit).

Reference document: [`golden/signal-lobby.json`](golden/signal-lobby.json). Wireframes drawn from it: [landscape](../design/lobby-landscape.svg), [portrait](../design/lobby-portrait.svg).

## Document

```rust
pub struct HomeDoc { pub schema: u32 /* 1 */, pub id: String, pub name: String, pub scene: Scene, pub hero: Option<Hero>, pub skin: SkinRef, pub stage: Stage, pub layouts: Layouts }
pub struct Scene { pub art: ArtRef, pub fit: Fit, pub focal: [f32; 2], pub scale: f32, pub dim: f32, pub blur: f32, pub parallax: f32, pub effects: Vec<Effect> }
pub struct Hero { pub art: ArtRef, pub anchor: [f32; 2], pub height: f32, pub flip: bool, pub parallax: f32, pub idle: Idle }
pub enum Fit { Cover, Contain }      pub enum Idle { Still, Breathe, Sway }
pub struct Effect { pub effect: EffectKind, pub amount: f32 }    pub enum EffectKind { Embers, Snow, Rain, Petals, Dust, Scanlines, Grain }
pub struct SkinRef { pub id: String, pub accent: Accent }
pub enum Accent { Auto, Fixed { hex: String } }                  // Auto follows the playing cover
pub struct Stage { pub perspective: f32, pub horizon: f32, pub motion: Motion }
pub struct Motion { pub pointer: f32, pub gyro: f32, pub beat: f32 }
pub struct Layouts { pub landscape: Layout, pub portrait: Layout }
pub struct Layout { pub stage: Option<StagePatch>, pub groups: Vec<Group> }
pub struct StagePatch { pub perspective: Option<f32>, pub horizon: Option<f32>, pub motion: Option<Motion> }       // overrides the document's stage for one orientation
pub struct Group { pub id: String, pub anchor: Anchor, pub margin: f32, pub min_pivot: f32, pub max_right: f32, pub valign: VAlign, pub vmargin: f32, pub yaw: f32, pub panels: Vec<Panel> }
pub enum Anchor { Left, Right }      pub enum VAlign { Top, Middle, Bottom }
pub struct Panel { pub id: String, pub widget: String, pub rect: [f32; 4], pub variant: Variant, pub action: Option<PanelAction>, pub config: serde_json::Value, pub hidden: bool }
pub enum Variant { Hero, Tile, Accent, Quiet, Bubble, Banner, Chip, Gauge, Bare }
pub enum PanelAction { Open(RouteKind), Play(String), Intent(String) }
```

Short JSON forms, because people write these files by hand: `"accent": "auto"` or `"#E9B44C"`; `"action": { "open": "player" }`, `{ "play": "vibe-radio" }`, `{ "intent": "next-preset" }`; in skins a `Paint` is `"#FFFFFFEE"` or `{ "angle": 90, "stops": [[0, "#FFFFFF"], [1, "#DDDDDD"]] }`.

| Field | Range | Out of range |
|---|---|---|
| `yaw` | -35 to 35 degrees | clamp |
| `perspective` | 0.35 to 3.0 × viewport width | clamp |
| `rect` w, h | at least 6 × 5 units | clamp |
| panels per layout | at most 40, script widgets at most 12 | reject the edit |
| unknown `widget` | | keep it, draw a "missing widget" panel |
| `schema` newer than the app | | open read-only, never overwrite |

- `play`: `vibe-radio`, `song-radio`, `shuffle-all`, `liked`, `forgotten-favourites`, `recently-added`, `most-played`.
- `intent`: `toggle`, `next`, `previous`, `like`, `hide-panels`, `next-preset`, `rescan`.

## Solver and projection

The Python in [`plan/tools/lobby.py`](../tools/lobby.py) is the reference. Rust (HOM-01) and Kotlin (AND-08) must match [`golden/projection.json`](golden/projection.json) within 0.05 px.

- 1 unit = 1 % of the shorter viewport side. `rect` is `[u, v, w, h]` inside the group's own plane.
- `P = perspective × W`, `cx = W/2`, `cy = horizon × H`. Yaw turns the plane around the vertical axis at the pivot. Vertical lines stay vertical.
- For a point `a` pixels along the plane at height `y`: `s = P / (P + a·sin yaw)`, `x' = cx + (pivot + a·cos yaw - cx)·s`, `y' = cy + (y - cy)·s`.
- Negative yaw brings the right edge towards the viewer.
- Right-anchored groups place the pivot so the right edge lands on `W - margin`. If the pivot would pass `minPivot × W`, the group shrinks instead (24-step bisection).
- Left-anchored groups shrink so the right edge stays left of `maxRight × W`.
- The group is solved at rest. Pointer or gyro pose moves only the camera (`yaw ± 3°`, `cx ± 1.2`, `cy ± 0.8` units), so panels never re-layout while moving.
- Inverse, for hit-testing and dragging: `a = P·(x - pivot) / (P·cos yaw - (x - cx)·sin yaw)`, then `y = cy + (y' - cy)/s`.
- Defaults come from measuring the Arknights reference: vanishing point 1.86 viewport widths from centre, horizon at 46.6 %. `perspective 0.60` with `yaw 18` gives 1.85.
- Groups with `yaw 0` are flat and use the ordinary UI path.

## Drawing it in GPUI

GPUI 0.3 has no perspective, no element transform and no custom shaders (checked in source, 2026-12-24). Everything below uses stock primitives, so it also works in the browser.

| Part | Technique |
|---|---|
| Panel shapes, borders, accent bars, gauges | `paint_path` with projected polygon points; curves are flattened first, then projected |
| Text on tilted panels | Shape the line, take glyph outlines (`skrifa`), project the points, `paint_path`. Cache by (text, font, size, group pose rounded to 0.1°) |
| Images on tilted panels | Vertical strips: `paint_image(bounds = strip, image_bounds = whole image scaled for that strip)`. Strip width 2 px. Exact, because yaw keeps verticals vertical |
| Slanted image edges | Cover the stair steps with a 1.5 px projected border path |
| Frosted panels | Blur the scene once on the CPU when it changes, then draw the blurred copy in strips inside the panel |
| Clicks, focus ring | Inverse projection, then a plain rectangle test |

SPK-01 must prove this at 60 fps before HOM-10 starts. Fallback: patch GPUI with one projected-texture primitive (ADR-07).

## Art links

```rust
pub enum ArtRef { Link { url: String, fallback: String }, File { path: String }, Cover, Builtin { id: String } }
pub enum ArtState { Ready { path: String, width: u32, height: u32, page: Option<String> }, Loading { fallback: String }, Fallback { id: String, reason: ArtProblem } }
pub enum ArtProblem { Offline, NotAnImage, TooLarge, Blocked, NotFound }
pub struct ArtPreview { pub link: String, pub image_url: String, pub page: Option<String>, pub path: String, pub width: u32, pub height: u32, pub bytes: u64, pub has_alpha: bool }   // answer to Query::ArtPreview
```

People paste any of these in settings, and it works:

| Pasted link | How it resolves |
|---|---|
| Direct image | Used as is |
| Wiki file page (`…/wiki/File:Name.png`) | `/api.php?action=query&titles=File:Name.png&prop=imageinfo&iiprop=url\|size\|mime&format=json` → `imageinfo[0].url` |
| Zerochan post (`zerochan.net/3125975`) | `https://www.zerochan.net/3125975?json` → `full` |
| Any other page | `og:image`, after confirming it is an image |

Load order: cache → network → previously cached copy → built-in fallback. The lobby never shows an empty hole or a spinner.

A `path` is a file on desktop and Android. In the browser it is a key; `Query::Blob` returns the bytes. `au_ui_kit::picture(path)` hides the difference.

- Limits: `http`/`https` only, 5 redirects, 15 s, 32 MiB, 8192 × 8192. Decide the type from magic bytes, never from the header. Accept PNG, JPEG, WebP, GIF. Reject SVG and HTML.
- Store a copy scaled to at most twice the display size. Animated files keep their frames up to 120 frames.
- Cache for good. Revalidate with the ETag after 30 days, in the background. Evict least recently used above 256 MiB; art used by a saved preset is never evicted.
- User agent: `Aurestia/<version>`. Zerochan's API rules ask for the project name **and the user's Zerochan username** and may ban anonymous clients, so append ` - <art.zerochan_user>` when set. At most 1 request per second per host.
- Never fake a browser user agent: the wiki's API answered an honest one and rejected a bare `Mozilla/5.0`.
- Keep the page URL and show "Art source" in the customise sheet, so artists get credit.
- The repository and the installers contain **links, never the artwork itself**. Every bundled image is original or openly licensed.

Browser limits (checked 2026-12-24): `static.zerochan.net` images allow cross-origin reads, so they work directly. `arknights.wiki.gg` sends no CORS header, and Zerochan's JSON is unconfirmed, so on the web both go through the relay's art proxy (CON-01). Without a relay, web shows the fallback and says why.

## Skins

A skin is a folder: `skin.json` plus fonts and textures. No code.

```rust
pub struct Skin { pub id: String, pub name: String, pub author: String, pub license: String, pub base: SkinBase, pub panel: PanelStyle, pub accent_panel: PanelStyle, pub quiet_panel: PanelStyle,
                  pub type_: SkinType, pub icon: IconStyle, pub bar: AccentBar, pub badge: BadgeStyle, pub gauge: GaugeStyle, pub motion: SkinMotion, pub sfx: BTreeMap<String, String> }
pub enum SkinBase { Light, Dark }
pub struct PanelStyle { pub fill: Paint, pub ink: String, pub ink_muted: String, pub border: Option<Stroke>, pub corner: Corner, pub corner_size: f32, pub texture: Option<Texture>, pub frosted: bool, pub shadow: f32 }
pub enum Paint { Solid(String), Linear { angle: f32, stops: Vec<(f32, String)> } }    pub enum Corner { Square, Round, Cut }
pub struct Stroke { pub color: String, pub width: f32 }                             pub struct Texture { pub file: String, pub opacity: f32, pub tile: bool }
pub struct SkinType { pub display: FontRef, pub body: FontRef, pub numeral: FontRef, pub caps: bool /* labels in capitals */, pub tracking: f32 }
pub struct FontRef { pub file: Option<String> /* None = UI face */, pub family: String, pub weight: u16 }
pub struct IconStyle { pub folder: Option<String> /* SVGs; None = the app's icons */, pub stroke: f32, pub watermark: f32 /* opacity */ }
pub struct AccentBar { pub edge: Edge, pub thickness: f32, pub overhang: f32 }      pub enum Edge { None, Top, Right, Bottom, Left }
pub struct BadgeStyle { pub fill: Paint, pub ink: String, pub corner: Corner }      pub struct GaugeStyle { pub fill: String, pub track: String, pub width: f32, pub round: bool }
pub struct SkinMotion { pub entrance: Entrance, pub press: Press, pub beat: f32 }   pub enum Entrance { Slide, Fade, None }   pub enum Press { Sink, Flash, Invert }
```

- Lengths are lobby units. `sfx` maps `press`, `open`, `back` and `swap` to a file; without a file there is silence.

- Colours are `#RRGGBBAA` or token names (`accent`, `surface`, `ink`). `accent` follows the album cover when `Accent::Auto`.
- The loader rejects a skin whose `ink` on `fill` is below 4.5:1 contrast at the default accent, and adjusts `accent` text at runtime to keep 4.5:1.
- Built-in ids: `aurestia.signal`, `.afterglow`, `.glacier`, `.vinyl`, `.lantern`, `.arcade`, `.blueprint`.

## Editing

```rust
pub enum EditOp { MovePanel { layout: LayoutKind, panel: String, group: String, rect: [f32; 4] }, AddPanel { layout: LayoutKind, group: String, panel: Panel }, RemovePanel { layout: LayoutKind, panel: String },
    SetPanel { layout: LayoutKind, panel: Panel }, SetGroup { layout: LayoutKind, group: Group }, AddGroup { layout: LayoutKind, group: Group }, RemoveGroup { layout: LayoutKind, group: String },
    SetScene { scene: Scene }, SetHero { hero: Option<Hero> }, SetSkin { skin: SkinRef }, SetStage { stage: Stage }, ResetLayout { layout: LayoutKind } }
```

- `apply(&HomeDoc, &EditOp) -> Result<HomeDoc, EditError>` is pure. Undo keeps 100 documents. A drag is one undo step.
- Snapping: 0.5 unit grid, plus the edges of other panels in the group within 1 unit.

```rust
pub enum LayoutKind { Landscape, Portrait }
pub enum EditError { NoSuchPanel, NoSuchGroup, DuplicateId, TooManyPanels, Invalid(String) }
pub struct PresetSummary { pub id: PresetId, pub name: String, pub builtin: bool, pub active: bool, pub skin: String }
pub struct PackReview { pub name: String, pub author: String, pub license: String, pub art_hosts: Vec<String>, pub widgets: Vec<WidgetReview>, pub has_skin: bool, pub warnings: Vec<String> }
```

## Theme pack (`.aurepack`)

- Zip: `pack.json` (`schema`, `name`, `author`, `license`, `home`), optional `skin/`, `widgets/<id>/`, `preview.webp`.
- Import never writes outside its own folder: reject absolute paths, `..`, symlinks, more than 500 files, more than 64 MiB unpacked.
- Import shows a review first (`PackReview`): what it contains, which hosts its art links use, which permissions its widgets want. Nothing is fetched or run before the user confirms.
- Export refuses to embed cached copies of linked art. It keeps the link.

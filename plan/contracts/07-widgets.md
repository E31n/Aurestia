# 07 · Widgets

Every tile of the lobby shows a widget, and **every built-in tile is an ordinary widget too**. People can open one, see how it is made, change it and keep their own version.

A widget is a folder with `widget.json`, and optionally `main.js` and pictures. There are two ways to make one:

| Kind | What it is | For |
|---|---|---|
| **Blocks** (`view`) | A tree of blocks with app data filled in. The builder in the app (HOM-17) edits exactly this. No code | Nearly everything, and all built-in tiles |
| **Script** (`main`) | JavaScript that returns the same tree | Logic that blocks cannot express |

The core turns either into a **frame**: the finished tree with real values. GPUI and Compose draw frames with their normal elements, so one widget works on every platform.

## Manifest

```json
{ "schema": 1, "id": "dev.example.playlist-peek", "name": "Playlist peek", "version": "1.0.0", "author": "Example", "license": "MIT",
  "size": { "min": [14, 10], "default": [28, 22], "max": [80, 60] },
  "uses": ["library", "playing", "do:queue"],
  "settings": [ { "key": "playlist", "kind": "playlist", "label": "Playlist" }, { "key": "rows", "kind": "number", "label": "Songs", "default": 4, "min": 1, "max": 10 } ],
  "data": { "songs": { "from": "tracks", "playlist": "{config.playlist}", "sort": "added", "limit": "{config.rows}" } },
  "view": { "kind": "column", "gap": 1, "pad": 2, "children": [
    { "kind": "text", "value": "{config.playlist.name|upper}", "role": "label" },
    { "kind": "each", "in": "{songs}", "show":
      { "kind": "row", "gap": 1, "press": { "name": "queue.play", "args": { "playlist": "{config.playlist}", "start": "{index}" } }, "children": [
        { "kind": "cover", "of": "{item.cover}", "size": 4 },
        { "kind": "text", "value": "{item.title}", "role": "body", "lines": 1, "grow": 1 },
        { "kind": "icon", "name": "soundwave", "if": "item.track == playing.track" } ] },
      "empty": { "kind": "text", "value": "Pick a playlist in this tile's settings", "role": "body" } } ] } }
```

- `size` is in lobby units. `views` instead of `view` gives several versions: `[{ "from": [40, 20], "view": … }, { "view": … }]`. The first one that fits the tile is used, so a bigger tile can show more.
- `size` limits the tile in the editor. On a phone a widget gets [fewer units](06-home.md#where-tiles-go), about half of them, so the last version must still look right far below `min`.
- `emblem` (optional) is the widget's own [emblem](06-home.md#skins). A skin may replace it. Without one, an icon in the skin's colours takes its place.
- A script widget has `main` instead of `view`, and `refresh`: `state` (when something it uses changes), `second` or `minute`.

## App data

Anything here can be shown in a widget: in blocks as `{playing.title}`, in scripts as `ctx.playing.title`. `uses` lists the topics a widget needs; that list is its permission.

| Topic | Values |
|---|---|
| `playing` | `active`, `status`, `title`, `artist`, `album`, `cover`, `track`, `liked`, `rating`, `position`, `duration`, `left`, `progress`, `format` (the nerd line), `source`, `speed` |
| `queue` | `name`, `count`, `left` (songs after this one), `leftTime`, `shuffle`, `repeat`, `currentKey` (empty without a current entry), `next` (up to 50 entries: `id` names the entry, `key` matches its future `currentKey` until the queue is edited, `track` the song, which can be there twice), `all` (every queue: `id`, `name`, `icon`, `count`, `title`) |
| `lyrics` | `state`, `line`, `next`, `translation`, `romanized`, `lines` (five around the current one) |
| `library` | `tracks`, `albums`, `artists`, `hours`, and every list below |
| `stats` | `today`, `week` (minutes), `streak`, `plays`, `topTracks`, `topArtists`, `topAlbums`, `days` (28 numbers), `hours` (24 numbers) |
| `sources` | `list` (`name`, `kind`, `state`, `songs`), `online`, `problems`. Never an address or a user name |
| `downloads` | `count`, `active`, `progress`, `used` |
| `sound` | `volume`, `muted`, `output`, `eq`, `crossfade`, `ambient` (list), `sleepLeft` |
| `system` | `time`, `date`, `greeting`, `battery`, `charging`, `online`. Needs no permission |
| `theme` | every colour token. Needs no permission |
| `config` | the settings of this tile |
| `size` | `w`, `h` of this tile in units |

Lists from the library are asked for in `data`, each under a name of its own:

| Field | Values |
|---|---|
| `from` | `tracks`, `albums`, `artists`, `playlists`, `recent`, `mixes`, `bookmarks`, `search` |
| filters | `playlist`, `album`, `artist`, `genre`, `source`, `liked`, `text`, `rules` (as in smart playlists) |
| `sort` | `title`, `artist`, `album`, `added`, `lastPlayed`, `playCount`, `duration`, `rating`, `year`, `random` |
| `pick` | `daily`: the same random choice all day |
| `limit` | at most 50 |

Items have `id`, `title`, `name`, `artist`, `album`, `cover`, `count`, `duration`, `track`, as far as they make sense. A mix also has `reason` and `covers`, a bookmark `at`, its place in the song in seconds.

## Filling in values

- `{path}` anywhere in a string. A string that is only `{path}` keeps its type, so `"limit": "{config.rows}"` is a number and `"in": "{songs}"` a list.
- `{path|filter}` formats: `time`, `hours`, `number`, `percent`, `clock`, `date` (`2026-12-25`), `day` (`Friday, 25 December`), `ago`, `upper`, `round`, `or:<text>`, `plural:<one>,<many>`, `scale:<from>,<to>,<low>,<high>` (from one range to another, never beyond its ends). Several filters run from left to right.
- `time` takes seconds (`2:41`), `hours` minutes (`2 h 30 min`), `percent` 0 to 1, and `clock`, `date` and `ago` milliseconds since 1970, shown as the clock on the wall has it. So `playing.position`, `duration` and `left` are in seconds. Text that is no number passes through as it is. `{{` and `}}` give braces.
- A missing value is not equal to a number, `true` or `false`, and counts as empty text beside a text. A list shows at most 200 entries.
- A missing value is empty text. Nothing in a widget can make a tile fail.
- `"if"` hides a block: `"playing.active"`, `"!lyrics.line"`, `"queue.left > 0"`, `"item.track == playing.track"`. One comparison (`==`, `!=`, `>`, `>=`, `<`, `<=`) of a path with a path, a number, `true`, `false` or a `'text'`.
- `each` repeats `show` for every entry of a list, with `item` and `index`; `empty` is shown when there is none.

| Written | Gives |
|---|---|
| `{playing.artist} · {playing.album\|or:Single}` | `Nova Kei · Single` |
| `{playing.left\|time} left` | `2:41 left` |
| `{queue.left} {queue.left\|plural:song,songs}` | `12 songs` |
| `{library.tracks\|number}` | `3 240` |

Values that change all the time have a `live.` name: `live.position`, `live.left`, `live.progress`, `live.volume`, `live.level`, `live.beat`, `live.clock`, `live.sleep`. The screen fills them in by itself in every frame, so a progress bar is smooth and costs nothing. They stand alone, never inside a longer text.

## Actions

Any app feature can be put on a tap, a double tap, a long press or the scroll wheel, of a whole tile ([`TileActions`](06-home.md#document)) or of a single block (`press`, `hold`). Written as `{ "name": "…", "args": { … } }`, or just `"playback.toggle"` without arguments.

| Name | Arguments | Permission |
|---|---|---|
| `playback.toggle`, `.play`, `.pause`, `.next`, `.previous`, `.stop` | | `do:playback` |
| `playback.seek`, `.volume`, `.speed`, `.pitch` | `to` or `by` | `do:playback` |
| `queue.play`, `queue.playNext`, `queue.add` | one of `track`, `album`, `artist`, `playlist`, `folder`, `mix`, `liked`, `list` (a name from `data`). Play also accepts `start` and `shuffle`. For a single track, `at` gives a bookmark position in seconds instead of a list index. | `do:queue` |
| `queue.jump`, `queue.switch`, `queue.shuffle`, `queue.repeat` | `item`: the `id` of an entry in `queue.next`; `to` for the others | `do:queue` |
| `track.like`, `track.rate`, `track.bookmark`, `playlist.add` | `track` (default: the playing one), `on`, `stars`, `playlist` | `do:library` |
| `downloads.add`, `sources.rescan` | as `queue.play`; `source` | `do:library` |
| `sound.eq`, `.output`, `.ambient`, `.sleep`, `.crossfade` | `profile`; `device`; `sound`, `volume`; `minutes`; `ms` | `do:sound` |
| `lyrics.translate`, `lyrics.layer` | `layer`, `on` | `do:playback` |
| `home.preset`, `home.hideTiles`, `theme.mode` | `to`: a preset, or `next` | `do:app` |
| `app.open` | `page` (any [route](10-ui.md)), `id`, `text`; without `page` it brings the window to the front | `do:app` |
| `app.command` | `id` of anything in the command palette, so later features are included by themselves | what the [command](10-ui.md) itself names |
| `web.open` | `url`; asks first | `do:app` |

## Blocks

| Block | Fields |
|---|---|
| `column`, `row` | `gap`, `align` (`start`, `center`, `end`, `stretch`), `justify` (`start`, `center`, `end`, `between`), `children` |
| `stack` | `children` on top of each other |
| `grid` | `columns`, `gap`, `children` |
| `scroll` | `children`; scrolls when they do not fit |
| `carousel` | `every` (seconds), `children`; shows dots, stops under the pointer |
| `each` | `in`, `max`, `show`, `empty` (blocks only) |
| `text` | `value`, `role` (`display`, `title`, `body`, `label`, `mono`, `numeral`), `color`, `align`, `lines`, `scale` |
| `cover` | `of`, `size` |
| `picture` | `art`: a file of the widget, a link, or a setting of kind `picture`; `fit` |
| `icon` | `name` (one of [the app's icons](10-ui.md#icons)), `size`, `color` |
| `emblem` | `size`: the moving sign of the widget this frame belongs to, from the skin or the widget itself. In a preview: of the manifest being edited |
| `bar`, `ring` | `value` 0 to 1, `color`, `track`; `ring` also `size`, `width`, `children` in its middle |
| `chart` | `values`, `style` (`bars`, `line`, `heat`), `color` |
| `stars` | `value`, `track`; a press rates |
| `spectrum` | `style` (any visualiser, also `burst` around a cover and `strings`), `bars`, `color`, `look`: an object of `thickness` 10 to 200, `length` 20 to 150, `rounding` 0 to 100, `tipSize` 50 to 400, `hole` 40 to 160 (all in percent) and `segments`, `tips`, `echo`, `flip`, `centred`, `fade` (true or false). `bars` and everything in `look` may come from a setting |
| `lyric` | the line being sung, word by word; `lines` 1 to 5, `translation`, `color` |
| `button` | `icon`, `text`, `look` (`filled`, `soft`, `plain`) |
| `slider` | `of`: `volume`, `position`, `speed`, `pitch`, `crossfade`, `ambient:<sound>`; `color` |
| `toggle` | `of`: `shuffle`, `repeat`, `liked`, `muted`, `eq`, `autoplay`, `ambient:<sound>`; `icon`, `color` |
| `space` | |

- Every block also takes `key`, `if`, `press`, `hold`, `grow`, `w`, `h`, `dx`, `dy`, `turn`, `lift`, `pad`, `fill`, `round`, `opacity`, `enter` (`none`, `fade`, `slide`, `type`), `pulse` (0 to 1, follows the beat) and `label` (for screen readers).
- `key` is an optional text template for visual identity within one tile, at most 128 characters. Omitted or empty means no identity. Use unique keys for a cover or a stack of artwork and words. When a key changes places across frames, its old drawing can move to the new bounds while the two drawings crossfade. New keys fade in from 96% size. Keys never decide which action runs. Reduced motion swaps immediately. The older `slide` entrance now fades and settles in place.
- `dx` and `dy` move the drawing without moving its neighbours, so things can overlap. `turn` lays a cover, picture or icon at an angle, in degrees. `lift` is how far a block rises under the pointer or with the focus.
- `w`, `h`, `dx`, `dy`, `turn` and `opacity` may come from the data: `"h": "{item.duration|scale:120,360,10,18}"`, `"turn": "{index|scale:0,4,-14,14}"`.
- Lengths are lobby units, inside a tile at least [8 px each](06-home.md#where-tiles-go). Fonts come from the skin by `role`, or from the tile's own style.
- Text sizes in units, the same on every platform: `display` 4.0, `title` 2.65, `body` 1.65, `label` 1.5, `mono` 1.5, `numeral` 4.4, times `scale` and the tile's `text_scale`.
- A colour is one string: `"accent"` is a token, `"#E9B44C"` a fixed colour, `"cover"` the main colour of `item.cover` (without a list: of the song that plays) and `"coverInk"` what can be read on it. In a frame they are `cover:42` and `coverInk:42`.
- `slider` and `toggle` talk to the app directly and need the matching `do:` permission.

## Scripts

```js
export default {
  render(ctx) {
    const next = ctx.queue.next.slice(0, ctx.config.count);
    return column({ gap: 1, pad: 2 }, [
      text("NEXT UP", { role: "label" }),
      ...next.map((t) => row({ gap: 1, press: "jump:" + t.id }, [cover(t.cover, { size: 4 }), text(t.title, { lines: 1 })])),
    ]);
  },
  onPress(id, ctx) { if (id.startsWith("jump:")) ctx.do("queue.jump", { item: Number(id.slice(5)) }); },
};
```

- `ctx` has one object per topic in `uses`, plus `system`, `theme`, `config`, `size`, `data` (the lists from the manifest) `now` in ms and `utcOffset` in minutes. A topic that was not granted is `undefined`. Nothing in it can be changed.
- There is one helper for each block: `column`, `row`, `stack`, `grid`, `scroll` and `carousel` take `(fields, children)` or only `(children)`; `text`, `cover`, `picture`, `icon`, `bar`, `chart`, `stars`, `slider` and `toggle` take `(value, fields)`; `ring` takes `(value, fields, children)`; the others `(fields)`. Children that are `false` or `null` are left out. Live values are `live.progress`, `live.left` and so on.
- The time stands still during a call: `Date` gives `ctx.now`, in UTC. `Math.random()` gives the same numbers all day, so a picture does not jump with every run.
- `net.get` answers with `{ text(), json() }`. What the host refuses is an error with a `code`: `notAllowed`, `rateLimited`, `full`, `offline`, `invalid` or `unavailable`.
- `ctx.do(name, args)` runs an action from the table above. It works only while a press is being answered, at most 4 times. `await ctx.net.get(url, { headers })` and `await ctx.storage.get/set(key)` are the only asynchronous calls.
- Not available: DOM, timers, `eval`, `Function`, dynamic `import`, `fetch`, `performance`, `WeakRef`.

## Frame

```rust
pub struct WidgetFrame { pub root: Node, pub revision: u64 }
pub struct Node { pub block: Block, pub common: Common }         // one JSON object; `kind` names the block
pub struct Common { pub press: Option<String>, pub hold: Option<String> /* ids for WidgetIntent::Press */, pub grow: f32, pub w: Option<f32>, pub h: Option<f32>, pub dx: f32, pub dy: f32, pub turn: f32, pub lift: f32, pub pad: f32, pub fill: Option<Color>, pub round: f32, pub opacity: f32,
                    pub enter: Enter, pub key: Option<String>, pub pulse: f32, pub label: Option<String> }
pub enum Block { Column { gap: f32, align: Align, justify: Justify, children: Vec<Node> }, Row { gap: f32, align: Align, justify: Justify, children: Vec<Node> }, Stack { children: Vec<Node> }, Grid { columns: u8, gap: f32, children: Vec<Node> },
    Scroll { children: Vec<Node> }, Carousel { every_s: f32, children: Vec<Node> }, Text { value: TextValue, role: TextRole, color: Color, align: TextAlign, lines: u8, scale: f32 }, Cover { of: Option<CoverId>, size: f32 },
    Picture { art: ArtState, fit: Fit }, Icon { name: String, size: f32, color: Color }, Emblem { size: f32 }, Bar { value: NumberValue, color: Color, track: Color }, Ring { value: NumberValue, size: f32, width: f32, color: Color, track: Color, children: Vec<Node> },
    Chart { values: Vec<f32>, style: ChartStyle, color: Color }, Stars { value: u8, track: Option<TrackId> }, Spectrum { style: String, bars: u8, color: Color }, Lyric { lines: u8, translation: bool, color: Color },
    Button { icon: Option<String>, text: Option<String>, look: ButtonLook }, Slider { of: Bind, color: Color }, Toggle { of: Bind, icon: Option<String>, color: Color }, Space }
pub enum TextValue { Fixed(String), Live(Live) }     pub enum NumberValue { Fixed(f32), Live(Live) }
pub enum Live { Position, Left, Progress, Volume, Level, Beat, Clock, Sleep }
pub enum Bind { Volume, Position, Speed, Pitch, Crossfade, Shuffle, Repeat, Liked, Muted, Eq, Autoplay, Ambient { sound: String } }
pub enum Color { Token(String), Fixed(Rgba) }        pub enum TextRole { Display, Title, Body, Label, Mono, Numeral }
pub enum Align { Start, Center, End, Stretch }       pub enum Justify { Start, Center, End, Between }     pub enum TextAlign { Start, Center, End }
pub enum Enter { None, Fade, Slide, Type }           pub enum ChartStyle { Bars, Line, Heat }             pub enum ButtonLook { Filled, Soft, Plain }
```

- The core turns a block it does not know into `Space` and names the problem, so older apps survive newer widgets. Renderers do the same in their fallback arm.
- Each widget has its own stream, `EngineApi::frame(instance)`; `instance` is the id of its tile. A new frame is sent only when `revision` changed, and frames arrive in order, so the last one always belongs to the newest size and settings.
- `Mount` for a tile that is already mounted changes its size and settings and keeps its script running. `Unmount` stops the work and keeps the last frame, so coming back to the lobby or turning the phone never shows an empty tile. The frame goes when its tile leaves the document; a preview has no tile and goes at once.
- `frame` never mounts anything. Before the first frame it holds an empty one: `Space`, revision 0.

## Host types

```rust
pub enum Permission { See { topic: String }, Do { area: String }, Net { host: String }, Storage }
pub enum WidgetSource { Folder(String), Zip(FileInput), Url(String) }
pub enum WidgetKind { Blocks, Script }     pub enum WidgetOrigin { Builtin, Installed, Own }
pub struct WidgetInfo { pub id: WidgetId, pub name: String, pub version: String, pub author: String, pub kind: WidgetKind, pub origin: WidgetOrigin, pub grants: Vec<Permission>, pub min: Size, pub default: Size, pub max: Size,
                        pub settings: Vec<SettingField>, pub emblem: Option<Emblem>, pub state: WidgetState }
pub enum WidgetState { Ready, Suspended { reason: String }, Broken { reason: String } }
pub struct WidgetReview { pub id: String, pub info: WidgetInfo, pub wants: Vec<Permission>, pub added_since_last: Vec<Permission>, pub art_hosts: Vec<String>, pub problems: Vec<Problem> /* what this app could not read in it */ }
pub struct SettingField { pub key: String, pub label: String, pub kind: FieldKind, pub default: serde_json::Value }
pub enum FieldKind { Text { max: u16 }, Number { min: f64, max: f64, step: f64 }, Toggle, Choice { options: Vec<String> }, Color, Icon, Picture, Font, Playlist, Album, Artist, Source, Mix, Page, Action }
pub struct WidgetCatalog { pub data: Vec<DataEntry>, pub actions: Vec<ActionEntry> }        // fills the pickers of the builder
pub struct DataEntry { pub path: String, pub label: String, pub list: bool, pub sample: serde_json::Value }     pub struct ActionEntry { pub name: String, pub label: String, pub args: Vec<SettingField>, pub needs: Permission }
```

- Ids: built-in widgets have no dot (`now-playing`), own ones start with `user.`, all others are reverse domain names (`dev.example.playlist-peek`).
- In JSON a permission is one string: `"library"`, `"do:queue"`, `"net:api.example.com"`, `"storage"`.
- `net:<host>`: HTTPS to exactly that host, scripts only, never to an address in the home network. 1 request per second, 256 KiB per answer, no cookies. Each such widget has its own row under Settings → Network and privacy.
- `storage`: 64 KiB of the widget's own key-value data.
- A widget can never read files, secrets, source addresses, other widgets, or the network beyond its hosts.
- `app.command` is no way around a permission: every command says which one a widget needs for it, and a command that says nothing cannot be run by a widget. The shell checks it, because the palette lives there.
- Built-in widgets and widgets the user made in the app need no permission dialog: they may do what their `uses` says. Everything else shows a review first.
- Only what the user set on this device may do everything (`grants` is `None`). Widgets of every kind, and actions from an imported lobby, carry the permissions they have.
- An update that asks for more stays on the old version until the user approves `added_since_last`.

## Limits

| Limit | Value | On breach |
|---|---|---|
| Blocks per frame | 300, depth 12 | Cut, and name the problem |
| Text per block | 500 characters | Cut |
| Runs per second and tile | 10 | Coalesce. A change waits 16 ms for others, so a new song costs one run and not four |
| Actions per press of a script | 4, of them one `web.open` | Ignore the rest, name the problem |
| Mounted widgets / of them scripts | 60 / 12 | Refuse to mount |
| Time per script call | 8 ms budget, killed at 50 ms. Promise jobs count, waiting for the host does not | Keep the last good frame; 3 kills in a minute suspends the widget with a visible reason |
| Work per script call | 120 million units of Wasmtime fuel. In the browser only the time counts | Kill the call and throw the instance away |
| Recursion | 256 KiB stack in QuickJS, 512 KiB in WebAssembly | Kill the call |
| Memory per script | 16 MiB of linear memory, with everything in it | Kill the call and throw the instance away |

- Script engine: QuickJS-ng as one WebAssembly module, with a private instance per script (ADR-37, [SPK-03](../spikes/SPK-03.md)). A script cannot load other modules: `import()` is a promise that fails.
- It runs on a background task, never on the UI or audio thread, and in the browser in a worker of its own, apart from the one with the database.
- Both kinds are pure: same data in, same frame out. Golden tests rely on it.

# 07 · Script widgets

A widget is a folder with `widget.json` and `main.js`. The script runs inside the Rust core and returns a **description** of what to show. Each platform draws that description natively, so one widget works on desktop, web and Android.

## Manifest

```json
{ "schema": 1, "id": "dev.example.next-up", "name": "Next up", "version": "1.0.0", "author": "Example", "license": "MIT", "main": "main.js",
  "size": { "min": [12, 8], "default": [26, 14], "max": [60, 40] }, "refresh": "state",
  "permissions": ["nowPlaying", "queue.read", "net:api.example.com"], "config": [{ "key": "count", "type": "number", "label": "Rows", "default": 3, "min": 1, "max": 6 }] }
```

- `refresh`: `state` (when something it reads changes), `second`, `minute`.

| Permission | Allows |
|---|---|
| `nowPlaying` | Title, artist, cover, position, status |
| `queue.read` | Next 50 items |
| `library.read` | Counts, search, album and artist lists |
| `stats.read` | Play counts and history totals |
| `playback.control` | `playback.*` and `queue.jumpTo` actions |
| `storage` | 64 KiB of its own key-value data |
| `net:<host>` | HTTPS to exactly that host. 1 request per second, 256 KiB per response, no cookies |

A widget can never read files, secrets, source addresses, other widgets, or the network beyond its hosts.

## Script

```js
export default {
  render(ctx) {
    const next = ctx.queue.next(ctx.config.count);
    return column({ gap: 1, pad: 2 }, [
      text("NEXT UP", { role: "label" }),
      ...next.map(t => row({ gap: 1, onPress: "jump:" + t.ordinal }, [cover(t.cover, { size: 4 }), text(t.title, { role: "body", lines: 1 })])),
    ]);
  },
  onPress(id, ctx) { if (id.startsWith("jump:")) ctx.actions.queue.jumpTo(Number(id.slice(5))); },
};
```

- `ctx`: `config`, `size {w, h}` in units, `theme` (token names to hex), `now` (ms), and one object per granted permission. A missing permission leaves the object `undefined`.
- `await ctx.net.get(url, { headers })` and `await ctx.storage.get/set(key)` are the only asynchronous calls.
- Not available: DOM, timers, `eval`, `Function`, dynamic `import`, `fetch`.

## Tree

```rust
pub struct WidgetFrame { pub root: Node, pub revision: u64 }
pub enum Node { Column { gap: f32, pad: f32, align: Align, children: Vec<Node>, press: Option<String> }, Row { gap: f32, pad: f32, align: Align, children: Vec<Node>, press: Option<String> },
    Stack { children: Vec<Node>, press: Option<String> }, Text { value: String, role: TextRole, color: Color, align: TextAlign, lines: u8 }, Cover { id: CoverId, size: f32, round: f32 }, Asset { path: String, w: f32, h: f32 },
    Icon { name: String, size: f32, color: Color }, Rect { w: f32, h: f32, fill: Color, round: f32 }, Bar { value: f32, h: f32, fill: Color, track: Color }, Ring { value: f32, size: f32, width: f32, fill: Color, track: Color },
    Spectrum { bars: u8, h: f32, fill: Color }, Spacer { grow: f32 } }
pub enum TextRole { Display, Title, Body, Label, Mono, Numeral }
pub enum Color { Token(String), Hex(String) }
pub enum Align { Start, Center, End, Stretch }     pub enum TextAlign { Start, Center, End }
```

- Lengths are lobby units. Text uses the skin's fonts by role; a script cannot choose a font.
- In JSON and in scripts a `Color` is one string: `"accent"` is a token, `"#E9B44C"` a fixed colour.
- `Spectrum` is drawn natively from the audio tap. The script never sees audio samples.

## Host types

```rust
pub enum Permission { NowPlaying, QueueRead, LibraryRead, StatsRead, PlaybackControl, Storage, Net { host: String } }
pub enum WidgetSource { Folder(String), Zip(Vec<u8>), Url(String) }
pub struct WidgetInfo { pub id: WidgetId, pub name: String, pub version: String, pub author: String, pub grants: Vec<Permission>, pub min: [f32; 2], pub default: [f32; 2], pub max: [f32; 2], pub config: Vec<ConfigField>, pub state: WidgetState }
pub enum WidgetState { Ready, Suspended { reason: String }, Broken { reason: String } }
pub struct WidgetReview { pub info: WidgetInfo, pub wants: Vec<Permission>, pub added_since_last: Vec<Permission> }
pub struct ConfigField { pub key: String, pub label: String, pub kind: ConfigKind, pub default: serde_json::Value }
pub enum ConfigKind { Text { max: u16 }, Number { min: f64, max: f64 }, Toggle, Choice { options: Vec<String> }, Color }
```

- An update that asks for more permissions stays on the old version until the user approves `added_since_last`.

## Limits

| Limit | Value | On breach |
|---|---|---|
| Time per `render` or `onPress` | 8 ms budget, killed at 50 ms | Keep the last good frame; 3 kills in a minute suspends the widget with a visible reason |
| Loop iterations per call | 200 000 | Kill the call |
| Recursion depth | 256 | Kill the call |
| Nodes per tree | 200, depth 12 | Reject the frame |
| Text per node | 500 characters | Cut |
| Renders per second | 10 | Coalesce |
| Mounted script widgets | 12 | Refuse to mount |
| Heap | 16 MiB target | SPK-03 decides how it is enforced |

- Engine: Boa 0.22 (pure Rust, runs on every target; `RuntimeLimits` covers loops, recursion and stack). It has no heap limit, so SPK-03 compares it with QuickJS before WGT-02 starts.
- One engine instance per widget, on a background task, never on the UI or audio thread.
- `render` is pure: same `ctx` in, same tree out. Golden tests rely on it.

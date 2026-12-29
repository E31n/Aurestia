# Sources and licences — Lobby mockup (`DSN-01`)

The mockup uses original artwork and open fonts without external font requests.

## Bundled fonts (subsetted WOFF, base64 inside `index.html`)

All five font families were subsetted to printable ASCII, Latin-1 accents, and common UI/typographic symbols using `fontTools` and encoded as WOFF 1.0 data URIs so `index.html` works offline and from `file://`.

| Family | Weights | Version | Licence | Origin / Copyright |
|---|---|---|---|---|
| Barlow Condensed | 500, 600, 700, 800 | 1.408 | SIL Open Font License 1.1 | Copyright 2017 The Barlow Project Authors (`https://github.com/jpt/barlow`) |
| Saira Condensed | 400, 600, 700 | 0.072 | SIL Open Font License 1.1 | Copyright 2016 The Saira Project Authors (`omnibus.type@gmail.com`), reserved font name "Saira" |
| Pixelify Sans | 400, 600, 700 | 1.000 | SIL Open Font License 1.1 | Copyright 2021 The Pixelify Sans Project Authors (`https://github.com/eifetx/Pixelify-Sans`) |
| Silkscreen | 400 | 1.001 | SIL Open Font License 1.1 | Copyright 2001 The Silkscreen Project Authors (`https://github.com/googlefonts/silkscreen`) |
| Inter | 400, 500, 600, 700 | 4.001 | SIL Open Font License 1.1 | Copyright 2016 The Inter Project Authors (`https://github.com/rsms/inter`) |

The subset derived from Saira Condensed uses the family name **Aurestia Mock Condensed** in both the font metadata and the mockup. See the [local SIL Open Font License](OFL.txt).

Silkscreen 400 is used for Arcade numerals, clocks, percentages, and counts so `0123456789:%/` stay visually distinct at every size.

## Bundled artwork (original)

Per the owner's decision, the mockup carries a single built-in backup scene and character shared across all three skins. All emblems, ornament, icons, and album covers are original vector or procedural canvas drawings created for this mockup.

- Backup scene: `dawn-relay` (original inline SVG).
- Backup character: `muse-01` (original inline SVG).
- Widget emblems: declarative single-colour SVG layer definitions (`circle`, `ring`, `arc`, `polygon`, `rect`, `line`, `cross`, `glyph`).
- Icons: inline geometric SVG stroke icons.
- Album covers: generated at runtime on HTML `<canvas>` using procedural palettes and geometry.
- Catalog metadata: all track titles, artists, albums, playlists, mixes, and sources are invented placeholder data.

## Embedded contracts (copied from this repository)

- `plan/contracts/golden/signal-lobby.json` — default document and tile geometry.
- `plan/contracts/golden/layout.json` — golden layout expectations checked in the console on load.

## External link (not stored in repository)

One optional built-in preset (`Wiki Operator (Amiya link)`) holds a remote link only; the artwork itself is never committed or bundled, and the original built-in `muse-01` character serves as the immediate fallback whenever the link cannot load:

- Subject: Amiya (standard portrait, safe for work)
- Credit page: `https://arknights.wiki.gg/wiki/File:Amiya.png`
- Direct image URL: `https://arknights.wiki.gg/images/Amiya.png?37fb56` (verified 646 × 1305 RGBA PNG via the wiki API on 2026-12-24; artwork belongs to its respective rights holders)

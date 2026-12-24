# Sources and licences — Lobby mockup (`DSN-01`)

Everything bundled inside `index.html` is original or openly licensed. No game artwork, copyrighted lyrics, or external font requests are stored in this repository.

## Bundled fonts (subsetted WOFF, base64 inside `index.html`)

All four font families were subsetted to printable ASCII, Latin-1 accents, and common UI/typographic symbols using `fontTools` and encoded as WOFF 1.0 data URIs so `index.html` works offline and from `file://`.

| Family | Weights | Version | Licence | Origin / Copyright |
|---|---|---|---|---|
| Barlow Condensed | 500, 600, 700, 800 | 1.408 | SIL Open Font License 1.1 | Copyright 2017 The Barlow Project Authors (`https://github.com/jpt/barlow`) |
| Saira Condensed | 400, 600, 700 | 0.072 | SIL Open Font License 1.1 | Copyright 2016 The Saira Project Authors (`omnibus.type@gmail.com`), reserved font name "Saira" |
| Pixelify Sans | 400, 600, 700 | 1.000 | SIL Open Font License 1.1 | Copyright 2021 The Pixelify Sans Project Authors (`https://github.com/eifetx/Pixelify-Sans`) |
| Inter | 400, 500, 600, 700 | 4.001 | SIL Open Font License 1.1 | Copyright 2016 The Inter Project Authors (`https://github.com/rsms/inter`) |

Licence text: `https://scripts.sil.org/OFL` / `https://openfontlicense.org`.

## Bundled artwork (original)

All scenes, characters, icons, and album covers embedded in `index.html` are original vector (SVG) or procedurally generated canvas drawings created specifically for this mockup. No external image files are bundled.

- Scenes: `dawn-relay`, `afterglow-roof`, `arcade-strip` (original inline SVG).
- Characters: `muse-01`, `echo-02`, `sprite-03` (original inline SVG / pixel matrix).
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

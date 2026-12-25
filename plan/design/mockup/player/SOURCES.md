# Sources and licences — Player mockup (`DSN-PLAYER`)

Everything bundled inside `index.html` is original or openly licensed. No external network requests, third-party scripts, copyrighted lyrics, game names, or artwork files are used.

## Embedded fonts (subsetted WOFF 1.0, base64 inside `index.html`)

Reused from the repository's lobby mockup (`plan/design/mockup/lobby/index.html`). All subsets cover printable ASCII, Latin-1 accents, and common UI/typographic symbols. CJK characters (used only in the optional Lyrics furigana demonstration track) fall back to system fonts per `plan/design/language.md`.

| Family | Weights | Version | Licence | Origin / Copyright |
|---|---|---|---|---|
| Barlow Condensed | 500, 600, 700, 800 | 1.408 | SIL Open Font License 1.1 | Copyright 2017 The Barlow Project Authors (`https://github.com/jpt/barlow`) |
| Inter | 400, 500, 600, 700 | 4.001 | SIL Open Font License 1.1 | Copyright 2016 The Inter Project Authors (`https://github.com/rsms/inter`) |

Licence text: `https://openfontlicense.org`.

## Embedded icons

70 single-colour filled icons copied directly from `ui/au-ui-kit/icons/solar.txt` and `ui/au-ui-kit/icons/own.txt`.

- **Solar** 1.2.18 (Bold style) by 480 Design, **CC BY 4.0** (`https://creativecommons.org/licenses/by/4.0/`), with the repository's heavier-line adjustments noted in `ui/au-ui-kit/icons/solar.txt`.
- **Search** (`search`) from `ui/au-ui-kit/icons/own.txt`, original to Aurestia under the repository's licence.

## Artwork and placeholder catalog

- Album covers: generated at runtime onto HTML `<canvas>` using original procedural geometry and palettes (including a dark amber cover, a bright cream/cerulean light cover, a teal drafting-grid cover, and a no-cover fallback sleeve).
- Pre-blurred backdrops: generated **once per song change** onto an offscreen canvas (`blur` + subtle grain/scrim baked into a static image) to match GPUI's pre-blurred image pipeline with zero per-frame filter passes.
- Songs, artists, album titles, bookmarks, queue entries, waveforms, and lyrics: 100% invented original placeholders created for this mockup.

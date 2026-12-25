# Sources and licences — Player mockup (v2)

Everything committed inside this folder is original or openly licensed. Copyrighted covers, audio files, extracted waveforms, blurred images, and lyrics are **never** committed; the page uses simple neutral placeholder covers and placeholder lyrics by default, and loads local files only if an untracked `private/` folder sits next to `index.html`.

## Embedded font (subsetted WOFF 1.0, base64 inside `index.html`)

Reused from the repository's lobby mockup (`plan/design/mockup/lobby/index.html`). Covers printable ASCII, Latin-1 accents, and common UI/typographic symbols. CJK characters fall back to system fonts per `plan/design/language.md`.

| Family | Weights | Version | Licence | Origin / Copyright |
|---|---|---|---|---|
| Inter | 400, 500, 600, 700 | 4.001 | SIL Open Font License 1.1 | Copyright 2016 The Inter Project Authors (`https://github.com/rsms/inter`) |

Licence text: `https://openfontlicense.org`.

## Embedded icons

40 single-colour filled icons copied directly from `ui/au-ui-kit/icons/solar.txt` and `ui/au-ui-kit/icons/own.txt`.

- **Solar** 1.2.18 (Bold style) by 480 Design, **CC BY 4.0** (`https://creativecommons.org/licenses/by/4.0/`), with the repository's heavier-line adjustments noted in `ui/au-ui-kit/icons/solar.txt`.
- **Search** (`search`) from `ui/au-ui-kit/icons/own.txt`, original to Aurestia under the repository's licence.

## Covers, audio, and lyrics

- Committed fallback covers: minimal neutral geometric artwork drawn on `<canvas>` at runtime.
- Local private preview (gitignored `private/`): `Halzion.png`, `Halzion.mp3`, `Yukitoki.png`, `Yukitoki.mp3`, and local `waveforms.js` are kept outside Git.
- Lyrics: placeholder lines only (`"First line of the song"`, …) plus a few invented Japanese lines with furigana to demonstrate reading layers. No copyrighted lyrics are included.
